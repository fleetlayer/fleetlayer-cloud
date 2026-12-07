//! Organizations' invitations as staff and the schedule see them: every open one, revoking one, and the hourly prune.
//! Split from `invitations` (sc-10758), which keeps inviting, accepting and members.

use laravel::auth::Authenticated;
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use super::invitations::{json_of, uuid};
use crate::models::User;

/// `GET /api/ui/staff/invitations` (staff): every invitation to an organization that's still open (pending and
/// unexpired), newest first, with its organization and who sent it.
pub async fn staff_list(Authenticated(user): Authenticated<User>) -> laravel::Result<Json<Value>> {
    if !user.staff {
        return Err(laravel::abort(404));
    }
    let rows = db::query!(
        "SELECT json_build_object('id', i.pid, \
           'invitee', COALESCE(i.email, '@' || i.login || CASE i.forge WHEN 'github' THEN ' (GitHub)' \
             WHEN 'gitlab' THEN ' (GitLab)' ELSE '' END), \
           'role', i.role, 'organization', json_build_object('slug', o.slug, 'name', o.name), \
           'invited_by', inviter.name, 'sends', i.sends, \
           'created_at', to_char(i.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), \
           'expires_at', to_char(i.expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'))::text AS j \
         FROM invitations i JOIN organizations o ON o.id = i.organization_id \
         LEFT JOIN users inviter ON inviter.id = i.invited_by \
         WHERE i.accepted_at IS NULL AND i.expires_at > now() ORDER BY i.id DESC LIMIT 500"
    )
    .select()
    .await?;
    let list: Vec<Value> = rows.iter().map(|r| json_of(&r.try_get::<String>("j")?)).collect::<laravel::Result<_>>()?;
    Ok(Json(json!({ "invitations": list })))
}

/// `DELETE /api/ui/staff/invitations/{id}` (staff): revoke an open invitation, as if its admin had withdrawn it.
pub async fn staff_revoke(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<String>,
) -> laravel::Result<Json<Value>> {
    if !user.staff {
        return Err(laravel::abort(404));
    }
    let pid = uuid(&id)?;
    let gone = db::query!("DELETE FROM invitations WHERE pid = {pid}::uuid AND accepted_at IS NULL").delete().await?;
    if gone == 0 {
        return Err(laravel::abort(404));
    }
    Ok(Json(json!({ "ok": true })))
}

/// Hourly, with the waitlist's prune: invitations nobody accepted go a week after they expire, with their emails.
///
/// # Errors
/// On a database error.
pub async fn prune() -> laravel::Result<u64> {
    let gone: Vec<i64> = db::query!(
        "DELETE FROM invitations WHERE accepted_at IS NULL AND expires_at < now() - interval '7 days' RETURNING id"
    )
    .select_as::<i64>()
    .await?;
    for id in &gone {
        let (key, prefix) = (format!("invited:{id}"), format!("invited:{id}:%"));
        db::query!("DELETE FROM emails WHERE kind = 'invited' AND (dedupe_key = {key} OR dedupe_key LIKE {prefix})")
            .delete()
            .await?;
    }
    Ok(gone.len() as u64)
}

/// An organization's pending invitations, newest first, expired ones included (its admins can send them again).
/// `waits_for_staff`: it names nobody with an account, and its sender can't admit someone new while sign-ups are
/// closed (`super::beta::admission`), so whoever it names waits on the waitlist for staff.
///
/// # Errors
/// On a database error.
pub async fn pending(org_id: i64) -> laravel::Result<Vec<Value>> {
    let closed = laravel::config().section::<crate::config::SignUps>().closed();
    let limit = laravel::config().section::<crate::config::SignUps>().admissions_per_person;
    let rows = db::query!(
        "SELECT json_build_object('id', i.pid, \
           'invitee', COALESCE(i.email, '@' || i.login || CASE i.forge WHEN 'github' THEN ' (GitHub)' \
             WHEN 'gitlab' THEN ' (GitLab)' ELSE '' END), \
           'email', i.email, 'forge', i.forge, 'login', i.login, 'role', i.role, \
           'created_at', to_char(i.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), \
           'expires_at', to_char(i.expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), \
           'expired', i.expires_at <= now(), \
           'waits_for_staff', {closed} AND i.for_user_id IS NULL \
             AND NOT (s.staff OR (EXISTS (SELECT 1 FROM beta_invites b WHERE b.accepted_by = s.id) \
                                  AND s.beta_admissions < {limit})) \
             AND NOT EXISTS (SELECT 1 FROM users u WHERE i.email IS NOT NULL AND lower(u.email) = lower(i.email)) \
             AND NOT EXISTS (SELECT 1 FROM identities d WHERE i.login IS NOT NULL AND d.forge = i.forge \
                               AND lower(d.login) = lower(i.login)))::text AS j \
         FROM invitations i JOIN users s ON s.id = i.invited_by \
         WHERE i.organization_id = {org_id} AND i.accepted_at IS NULL ORDER BY i.id DESC"
    )
    .select()
    .await?;
    rows.iter().map(|r| json_of(&r.try_get::<String>("j")?)).collect()
}
