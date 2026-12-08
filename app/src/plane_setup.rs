//! A hosted plane's setup code (sc-9504): an admin gets one to give the owner's Fleetlayer app, which sets the plane up
//! around the owner's recovery key (the cells side's sc-9507). Each code comes fresh from the cell provisioner, replaces
//! the one before, and is shown once: the app neither stores nor logs it, only its SHA-256, so the CLI can ask which
//! plane ID the cell holding it reported ([`by_setup_code`], sc-10896).

use laravel::auth::Authenticated;
use laravel::config::Section;
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::auth::Role;
use crate::config::Onboarding;
use crate::models::User;

/// How long the cell may take to read a new setup code (Kubernetes updates a mounted Secret within about a minute).
pub const SETUP_CODE_DELAY_SECS: i64 = 90;

/// The least time between two setup codes for one plane: each rewrites the cell's secret, and a code replaced while
/// its owner types it is a code that fails.
pub const SETUP_CODE_EVERY_SECS: i64 = 20;

/// `POST /api/ui/orgs/{org}/planes/{id}/setup-code`: `{setup_code, usable_at}`, a new setup code for the plane,
/// replacing the one before, which the cell takes by `usable_at`. Shown once: the app keeps only its SHA-256. 403
/// for a member who isn't an admin, and for any admin but the one who asked for the plane while that one is still an
/// admin; 409 while the plane isn't running, or once it's set up; 429 within
/// [`SETUP_CODE_EVERY_SECS`] of the last one; 503 when the provisioner isn't configured or can't be reached.
pub async fn setup_code(
    Authenticated(user): Authenticated<User>,
    onboarding: Section<Onboarding>,
    Params((org, id)): Params<(String, String)>,
) -> laravel::Result<laravel::http::Response> {
    if !onboarding.enabled {
        return Err(laravel::abort(404));
    }
    let (org_id, _, role) = crate::auth::invitations::org_role(&user, &org).await?;
    let pid = laravel::str::Uuid::parse_str(&id).map_err(|_| laravel::abort(404))?.to_string();
    let row = db::query!(
        "SELECT p.name, p.state, p.plane_id IS NOT NULL OR p.has_root AS set_up, c.id AS holder, c.name AS holder_name \
         FROM planes p LEFT JOIN LATERAL (SELECT u.id, u.name FROM users u \
             JOIN memberships m ON m.user_id = u.id AND m.organization_id = p.organization_id AND m.role = 'admin' \
             WHERE u.id = p.created_by) c ON true \
         WHERE p.organization_id = {org_id} AND p.pid::text = {pid} AND p.deleted_at IS NULL"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::abort(404))?;
    if role < Role::Admin {
        return Err(laravel::abort_with(403, "only admins can get the plane's setup code"));
    }
    let (name, state, set_up): (String, String, bool) =
        (row.try_get("name")?, row.try_get("state")?, row.try_get("set_up")?);
    // Whoever asked for the plane, while they're an admin, so another admin can't set up its root first or keep
    // replacing their code (sc-10760)
    if let Some(holder) = row.try_get::<Option<i64>>("holder")?
        && holder != user.id
    {
        let holder_name: String = row.try_get("holder_name")?;
        return Err(laravel::abort_with(
            403,
            format!("only {holder_name}, who asked for this plane, can get its setup code"),
        ));
    }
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
    let every = SETUP_CODE_EVERY_SECS;
    let allowed: Option<i64> = db::query!(
        "UPDATE planes SET setup_code_at = now() WHERE pid::text = {pid} \
           AND (setup_code_at IS NULL OR setup_code_at < now() - make_interval(secs => {every})) RETURNING id"
    )
    .scalar()
    .await?;
    if allowed.is_none() {
        return Err(laravel::abort_with(429, "you just got a setup code: wait a few seconds for another"));
    }
    let unavailable = || laravel::abort_with(503, "the plane's cell didn't answer: try again in a minute");
    match provisioner.setup_code(&name).await {
        Ok(crate::cells::SetupCode::New(code)) => {
            let hash = hex::encode(Sha256::digest(code.as_bytes()));
            db::query!("UPDATE planes SET setup_code_sha256 = {hash} WHERE pid::text = {pid}").update().await?;
            tracing::info!(org_id, plane = %pid, by = user.id, "new setup code");
            let usable_at =
                laravel::now().timestamp() + laravel::time::SignedDuration::from_secs(SETUP_CODE_DELAY_SECS);
            Ok(laravel::http::Response::new(Json(json!({ "setup_code": code, "usable_at": usable_at.to_string() })))
                .with_header("cache-control", "no-store"))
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

/// `GET /api/v1/planes/by-setup-code/{sha256}`, no sign-in: `{plane_id}` for the plane whose latest setup code has this
/// SHA-256 (lowercase hex). The ID is the one its cell reported to the provisioner inside the cluster (`crate::cells`),
/// never anything that came through the plane's public address, so `fleetlayer plane root init` can check the plane it
/// just set up is the one this code belongs to (sc-10896). `null` until the cells job has seen it (within about a
/// minute); 404 for a hash no plane holds.
pub async fn by_setup_code(Params(hash): Params<String>) -> laravel::Result<laravel::http::Response> {
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err(laravel::abort(404));
    }
    let row = db::query!("SELECT plane_id FROM planes WHERE setup_code_sha256 = {hash} AND deleted_at IS NULL")
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
    let plane_id: Option<String> = row.try_get("plane_id")?;
    let body: Value = json!({ "plane_id": plane_id });
    Ok(laravel::http::Response::new(Json(body)).with_header("cache-control", "no-store"))
}
