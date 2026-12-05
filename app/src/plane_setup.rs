//! A hosted plane's setup code (sc-9504): an admin gets one to give the owner's Fleetlayer app, which sets the plane up
//! around the owner's recovery key (the cells side's sc-9507). Each code comes fresh from the cell provisioner, replaces
//! the one before, and is shown once: the app neither stores nor logs it.

use laravel::auth::Authenticated;
use laravel::config::Section;
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::auth::Role;
use crate::config::Onboarding;
use crate::models::User;

/// How long the cell may take to read a new setup code (Kubernetes updates a mounted Secret within about a minute).
pub const SETUP_CODE_DELAY_SECS: i64 = 90;

/// `POST /api/ui/orgs/{org}/planes/{id}/setup-code`: `{setup_code, usable_at}`, a new setup code for the plane,
/// replacing the one before, which the cell takes by `usable_at`. Shown once: the app neither stores nor logs it. 403
/// for a member who isn't an admin; 409 while the plane isn't running, or once it's set up; 503 when the provisioner
/// isn't configured or can't be reached.
pub async fn setup_code(
    Authenticated(user): Authenticated<User>,
    onboarding: Section<Onboarding>,
    Params((org, id)): Params<(String, String)>,
) -> laravel::Result<Json<Value>> {
    if !onboarding.enabled {
        return Err(laravel::abort(404));
    }
    let (org_id, _, role) = crate::auth::invitations::org_role(&user, &org).await?;
    let pid = laravel::str::Uuid::parse_str(&id).map_err(|_| laravel::abort(404))?.to_string();
    let row = db::query!(
        "SELECT name, state, plane_id IS NOT NULL OR has_root AS set_up FROM planes \
         WHERE organization_id = {org_id} AND pid::text = {pid} AND deleted_at IS NULL"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::abort(404))?;
    if role < Role::Admin {
        return Err(laravel::abort_with(403, "only admins can get the plane's setup code"));
    }
    let (name, state, set_up): (String, String, bool) =
        (row.try_get("name")?, row.try_get("state")?, row.try_get("set_up")?);
    if set_up {
        return Err(laravel::abort_with(409, "the plane is set up already"));
    }
    if state != "ready" {
        return Err(laravel::abort_with(409, "the plane isn't running yet"));
    }
    let config = laravel::config();
    let provisioner = crate::cells::Provisioner::from_settings(&config.section::<crate::config::Config>().cells)
        .ok()
        .flatten()
        .ok_or_else(|| laravel::abort_with(503, "setup codes aren't available right now"))?;
    let unavailable = || laravel::abort_with(503, "the plane's cell didn't answer: try again in a minute");
    match provisioner.setup_code(&name).await {
        Ok(crate::cells::SetupCode::New(code)) => {
            tracing::info!(org_id, plane = %pid, by = user.id, "new setup code");
            let usable_at =
                laravel::now().timestamp() + laravel::time::SignedDuration::from_secs(SETUP_CODE_DELAY_SECS);
            Ok(Json(json!({ "setup_code": code, "usable_at": usable_at.to_string() })))
        }
        Ok(crate::cells::SetupCode::SetUp) => {
            db::query!("UPDATE planes SET waiting_for_owner = false WHERE pid::text = {pid}").update().await?;
            Err(laravel::abort_with(409, "the plane is set up already"))
        }
        Ok(crate::cells::SetupCode::Unknown) => {
            tracing::error!(plane = %pid, name, "the provisioner doesn't know a running plane's cell");
            Err(unavailable())
        }
        Err(e) => {
            tracing::error!(plane = %pid, error = %e, "setup code");
            Err(unavailable())
        }
    }
}
