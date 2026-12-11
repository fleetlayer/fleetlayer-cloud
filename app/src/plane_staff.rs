//! Staff's view of hosted planes (sc-9535): every plane asked for, and releasing a name someone holds without a
//! running plane behind it, recorded in `admin_audit`. While sign-up is invite-only that, with the reserved names, is
//! how a squatted name is handled.

use laravel::auth::Authenticated;
use laravel::config::Section;
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::config::{Onboarding, Support};
use crate::models::User;
use crate::planes::enabled;

fn staff_only(user: &User) -> laravel::Result<()> {
    if user.staff { Ok(()) } else { Err(laravel::abort(404)) }
}

/// `GET /api/ui/staff/planes` (staff): the newest 500 planes asked for, with their organization and who asked, and
/// whether support windows are on (`crate::support_staff`), for the link to a sent plane's.
pub async fn staff_list(
    Authenticated(user): Authenticated<User>,
    onboarding: Section<Onboarding>,
    support: Section<Support>,
) -> laravel::Result<Json<Value>> {
    enabled(&onboarding)?;
    staff_only(&user)?;
    let list = db::query!(
        "SELECT p.pid::text AS id, p.name, p.api_url, p.state, o.slug AS org_slug, o.name AS org_name, u.name AS created_by, \
           to_char(p.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at, \
           to_char(p.deleted_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS deleted_at, \
           p.sent_at IS NOT NULL AS sent \
         FROM planes p JOIN organizations o ON o.id = p.organization_id LEFT JOIN users u ON u.id = p.created_by \
         ORDER BY p.id DESC LIMIT 500"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        let name: String = r.try_get("name")?;
        let api_url: Option<String> = r.try_get("api_url")?;
        let state: String = r.try_get("state")?;
        let deleted_at: Option<String> = r.try_get("deleted_at")?;
        let sent: bool = r.try_get("sent")?;
        Ok(json!({
            "id": r.try_get::<String>("id")?,
            "address": crate::planes::address(&name, api_url.as_deref()),
            "name": name,
            "releasable": deleted_at.is_none() && releasable(&state, sent),
            "sent": sent,
            "deleted_at": deleted_at,
            "state": state,
            "organization": { "slug": r.try_get::<String>("org_slug")?, "name": r.try_get::<String>("org_name")? },
            "created_by": r.try_get::<Option<String>>("created_by")?,
            "created_at": r.try_get::<String>("created_at")?,
        }))
    })
    .collect::<laravel::Result<Vec<_>>>()?;
    Ok(Json(json!({ "planes": list, "support_windows": support.windows })))
}

/// A name can be released while the provisioner was never asked for its cell: once asked, it holds the name for that
/// plane, and the cell has to be deleted there first (which comes with deleting planes).
fn releasable(state: &str, sent: bool) -> bool {
    state == "requested" && !sent
}

/// `DELETE /api/ui/staff/planes/{id}` (staff): release a held name: the plane's row goes, so its organization can ask
/// again and anyone can take the name. 409 for a plane that's starting or running.
pub async fn staff_release(
    Authenticated(user): Authenticated<User>,
    onboarding: Section<Onboarding>,
    Params(id): Params<String>,
) -> laravel::Result<Json<Value>> {
    enabled(&onboarding)?;
    staff_only(&user)?;
    let pid = laravel::str::Uuid::parse_str(&id).map_err(|_| laravel::abort(404))?.to_string();
    let staff_id = user.id;
    let released = db::transaction(async |tx| {
        let row = db::query!(
            tx,
            "SELECT p.id, p.name, p.state, p.sent_at IS NOT NULL AS sent, o.slug \
             FROM planes p JOIN organizations o ON o.id = p.organization_id \
             WHERE p.pid = {pid}::uuid AND p.deleted_at IS NULL FOR UPDATE OF p"
        )
        .select_one()
        .await?;
        let Some(row) = row else { return Ok(Err(404)) };
        let (plane_id, name, state, org): (i64, String, String, String) =
            (row.try_get("id")?, row.try_get("name")?, row.try_get("state")?, row.try_get("slug")?);
        if !releasable(&state, row.try_get("sent")?) {
            return Ok(Err(409));
        }
        db::query!(tx, "DELETE FROM planes WHERE id = {plane_id}").delete().await?;
        let arguments = json!({ "plane": pid, "name": name, "organization": org, "state": state }).to_string();
        db::query!(
            tx,
            "INSERT INTO admin_audit (user_id, client, tool, arguments, ok) \
             VALUES ({staff_id}, 'web', 'planes.release_name', {arguments}::jsonb, true)"
        )
        .insert()
        .await?;
        Ok(Ok(()))
    })
    .await?;
    match released {
        Ok(()) => Ok(Json(json!({ "ok": true }))),
        Err(409) => Err(laravel::abort_with(
            409,
            "its cell was asked for: only a name the provisioner was never asked about can be released",
        )),
        Err(code) => Err(laravel::abort(code)),
    }
}
