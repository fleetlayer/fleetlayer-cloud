//! Support access windows in the staff console (sc-10773), while `FLEETLAYER_SUPPORT_WINDOWS` is on. Staff see a
//! plane's windows, relay an ask they signed on their own machine (`fleetlayer support ask --print`), follow it until an
//! owner decides, and close it early. The app checks a pasted ask is the right shape, for this plane and from the staff
//! member signed in, and passes it on unchanged (`crate::support_windows`): the plane checks the signatures, so nothing
//! here can open a window or act in one. Each ask and close is an `admin_audit` row, written before it's relayed (what
//! the paste claims, the body's SHA-256 and nonce, to match the plane's witnessed entry) and completed with the plane's
//! answer. A staff member relays at most [`ASKS_PER_HOUR`] asks an hour, since each one reaches an owner's phone.

use laravel::auth::Authenticated;
use laravel::config::Section;
use laravel::db;
use laravel::prelude::*;
use serde_json::{Map, Value, json};
use sha2::Digest as _;

use crate::cells::Provisioner;
use crate::config::{Onboarding, Support};
use crate::models::User;
use crate::support_windows::{Answer, Window, is_window_id};

/// The longest paste the console takes: a certificate and an ask are well under 2 KiB.
const MAX_PASTE: usize = 16 * 1024;

pub fn routes(route: &mut Router) {
    route.get("/api/ui/staff/planes/{id}/support-windows", list);
    route.post("/api/ui/staff/planes/{id}/support-windows", ask);
    route.get("/api/ui/staff/planes/{id}/support-windows/{window}", show);
    route.post("/api/ui/staff/planes/{id}/support-windows/{window}/close", close);
}

/// A plane as the support pages need it.
struct Plane {
    pid: String,
    name: String,
    /// Its own https address once it runs (`crate::planes::address`).
    api_url: Option<String>,
    plane_id: Option<String>,
    organization: Value,
}

/// The plane `id`, for staff while support windows are on, and the provisioner to reach its cell. 404 for anyone
/// else, or while either setting is off; 409 for a plane whose cell was never asked for; 503 without a provisioner.
async fn plane(
    user: &User,
    onboarding: &Onboarding,
    support: &Support,
    id: &str,
) -> laravel::Result<(Plane, Provisioner)> {
    if !onboarding.enabled || !support.windows || !user.staff {
        return Err(laravel::abort(404));
    }
    let pid = laravel::str::Uuid::parse_str(id).map_err(|_| laravel::abort(404))?.to_string();
    let row = db::query!(
        "SELECT p.name, p.api_url, p.plane_id, p.sent_at IS NOT NULL AS sent, o.slug, o.name AS org_name \
         FROM planes p JOIN organizations o ON o.id = p.organization_id \
         WHERE p.pid = {pid}::uuid AND p.deleted_at IS NULL"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::abort(404))?;
    if !row.try_get::<bool>("sent")? {
        return Err(laravel::abort_with(409, "this plane's cell hasn't been asked for: there's nothing to read"));
    }
    let config = laravel::config();
    let provisioner = Provisioner::from_settings(&config.section::<crate::config::Config>().cells)
        .ok()
        .flatten()
        .ok_or_else(|| laravel::abort_with(503, "the cell provisioner isn't configured"))?;
    let organization = json!({ "slug": row.try_get::<String>("slug")?, "name": row.try_get::<String>("org_name")? });
    let (name, api_url) = (row.try_get("name")?, row.try_get("api_url")?);
    Ok((Plane { pid, name, api_url, plane_id: row.try_get("plane_id")?, organization }, provisioner))
}

/// The answer as the console gives it: the value, or the plane's refusal with a status staff can act on.
fn give<T>(answer: laravel::Result<Answer<T>>, plane: &Plane) -> laravel::Result<T> {
    match answer {
        Ok(Answer::Ok(t)) => Ok(t),
        Ok(Answer::Refused { status, error, .. }) => Err(laravel::abort_with(refused_status(status), error)),
        Err(e) => {
            tracing::error!(plane = %plane.pid, error = %e, "support windows");
            Err(laravel::abort_with(503, "the plane's cell didn't answer: try again in a minute"))
        }
    }
}

/// The plane refused (`status`): 422 for what staff pasted, 429 for too many, 409 for the rest (another window, the
/// cell unknown, windows off there), so the console's 404 keeps meaning "not here".
fn refused_status(status: u16) -> u16 {
    match status {
        400 | 422 => 422,
        429 => 429,
        _ => 409,
    }
}

/// `GET /api/ui/staff/planes/{id}/support-windows` (staff): `{plane, you, windows}`, the plane's windows newest first,
/// with its ID for the ask's command and the staff member's pid, which their certificate must name.
pub async fn list(
    Authenticated(user): Authenticated<User>,
    onboarding: Section<Onboarding>,
    support: Section<Support>,
    Params(id): Params<String>,
) -> laravel::Result<Json<Value>> {
    let (plane, provisioner) = plane(&user, &onboarding, &support, &id).await?;
    let windows = give(provisioner.support_windows(&plane.name).await, &plane)?;
    Ok(Json(json!({
        "plane": {
            "id": plane.pid,
            "name": plane.name,
            "address": crate::planes::address(&plane.name, plane.api_url.as_deref()),
            "plane_id": plane.plane_id,
            "organization": plane.organization,
        },
        "you": user.pid.to_string(),
        "windows": windows,
    })))
}

/// `GET /api/ui/staff/planes/{id}/support-windows/{window}` (staff): `{window}`, which the console asks every few
/// seconds while it waits or is open.
pub async fn show(
    Authenticated(user): Authenticated<User>,
    onboarding: Section<Onboarding>,
    support: Section<Support>,
    Params((id, window)): Params<(String, String)>,
) -> laravel::Result<Json<Value>> {
    let (plane, provisioner) = plane(&user, &onboarding, &support, &id).await?;
    if !is_window_id(&window) {
        return Err(laravel::abort(404));
    }
    let window = give(provisioner.support_window(&plane.name, &window).await, &plane)?;
    Ok(Json(json!({ "window": window })))
}

/// A signed object as the staff command prints it: exactly `payload` (an object), `kid` and `sig`.
fn is_signed(v: &Value) -> bool {
    let Some(o) = v.as_object() else { return false };
    let text = |k: &str, max: usize| o.get(k).and_then(Value::as_str).is_some_and(|s| !s.is_empty() && s.len() <= max);
    o.len() == 3 && o.get("payload").is_some_and(Value::is_object) && text("kid", 64) && text("sig", 200)
}

/// What staff pasted, parsed: an object with exactly `keys`, each signed.
fn pasted(text: &str, keys: &[&str], command: &str) -> laravel::Result<Map<String, Value>> {
    let refuse =
        || laravel::abort_with(422, format!("paste exactly what `fleetlayer support {command} --print` printed"));
    if text.len() > MAX_PASTE {
        return Err(refuse());
    }
    let Ok(Value::Object(o)) = serde_json::from_str::<Value>(text.trim()) else { return Err(refuse()) };
    if o.len() != keys.len() || !keys.iter().all(|k| o.get(*k).is_some_and(is_signed)) {
        return Err(refuse());
    }
    Ok(o)
}

/// The pasted text in a request's body (`{"signed": "…"}`), or `None` when it has none.
fn paste(body: &Value) -> laravel::Result<Option<&str>> {
    match &body["signed"] {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s)),
        _ => Err(laravel::abort_with(422, "the signed request goes in `signed`, as the text the command printed")),
    }
}

/// Start a relayed ask's or close's `admin_audit` row before it goes out (`answer` null, not ok), so a relay never
/// happens without one; [`answered`] fills it in. Returns its ID.
async fn audit_start(user: &User, tool: &str, arguments: &Value) -> laravel::Result<i64> {
    let staff_id = user.id;
    let arguments = arguments.to_string();
    db::query!(
        "INSERT INTO admin_audit (user_id, client, tool, arguments, ok) \
         VALUES ({staff_id}, 'web', {tool}, {arguments}::jsonb, false) RETURNING id"
    )
    .scalar()
    .await?
    .ok_or_else(|| laravel::Error::msg("admin_audit returned no row"))
}

/// Record what the plane answered on row `id` ([`audit_start`]). The relay has happened by now, so a failure here is
/// logged as an error, not hidden behind the answer.
async fn answered(id: i64, answer: &laravel::Result<Answer<Window>>) {
    let (result, ok) = outcome(answer);
    let result = result.to_string();
    let update = db::query!(
        "UPDATE admin_audit SET arguments = arguments || jsonb_build_object('answer', {result}::jsonb), ok = {ok} \
         WHERE id = {id}"
    )
    .update()
    .await;
    if let Err(e) = update {
        tracing::error!(audit = id, error = %e, "a relayed support window request's audit row wasn't completed");
    }
}

/// What the plane answered, for `admin_audit`: the window as the plane confirmed it (its ID, the ticket, the reason,
/// the staff member's name and the key's fingerprint), or the refusal.
fn outcome(answer: &laravel::Result<Answer<Window>>) -> (Value, bool) {
    let confirmed = |w: &Window| {
        json!({
            "window": w.id, "state": w.state, "ticket": w.ticket, "reason": w.reason, "staff_name": w.staff_name,
            "key_fingerprint": w.key_fingerprint, "minutes": w.minutes,
        })
    };
    match answer {
        Ok(Answer::Ok(w)) => (confirmed(w), true),
        Ok(Answer::Refused { status, error, window }) => (
            json!({ "refused": { "status": status, "error": error }, "named": window.as_deref().map(confirmed) }),
            false,
        ),
        // The client's own words: the status it got (a 5xx: the provisioner, or the plane behind it, failed) or why
        // it couldn't reach the provisioner; never a body
        Err(e) => (
            json!({ "refused": { "status": null, "error": e.to_string().chars().take(300).collect::<String>() } }),
            false,
        ),
    }
}

/// A body to relay, serialised once: the exact bytes that go out, and their SHA-256 to match the audit row with the
/// plane's witnessed entry.
fn serialised(body: &Value) -> laravel::Result<(Vec<u8>, String)> {
    let bytes = serde_json::to_vec(body).map_err(|e| laravel::Error::msg(e.to_string()))?;
    let sha = hex::encode(sha2::Sha256::digest(&bytes));
    Ok((bytes, sha))
}

/// The most asks one staff member may relay in an hour, across every plane: each one pushes to an owner's phone.
pub const ASKS_PER_HOUR: i64 = 10;

/// Refuse an ask the plane would refuse anyway, with a clearer error and no pointless prompt: minutes out of range, an
/// empty or odd ticket or reason, a certificate past its time.
fn sane(cert: &Value, request: &Value) -> laravel::Result<()> {
    let plain = |v: &Value, max: usize| {
        v.as_str().is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= max && !s.chars().any(char::is_control))
    };
    let refuse = |why: &str| Err(laravel::abort_with(422, why.to_string()));
    if !request["minutes"].as_u64().is_some_and(|m| (1..=crate::support_windows::MAX_MINUTES).contains(&m)) {
        return refuse("a window is 1 to 60 minutes: ask again with --minutes in that range");
    }
    if !plain(&request["ticket"], 100) {
        return refuse("the ask needs a ticket (--ticket sc-…)");
    }
    if !plain(&request["reason"], 500) {
        return refuse("the ask needs a reason the owner can read, at most 500 characters");
    }
    if !cert["not_after"].as_i64().is_some_and(|t| t > laravel::now().timestamp().as_second()) {
        return refuse("your support certificate has run out: get a new one");
    }
    Ok(())
}

/// `POST /api/ui/staff/planes/{id}/support-windows` (staff) `{signed}`: relay the ask the staff member signed, and
/// answer `{window}`. 422 when the paste isn't an ask, is for another plane or cell, or names another staff member
/// than the one signed in, or asks for what the plane would refuse ([`sane`]), and with the plane's reason when it
/// refuses one; 409 while the plane isn't set up, or another window is open or waiting (which the list then shows); 429
/// past [`ASKS_PER_HOUR`].
pub async fn ask(
    Authenticated(user): Authenticated<User>,
    onboarding: Section<Onboarding>,
    support: Section<Support>,
    Params(id): Params<String>,
    Json(body): Json<Value>,
) -> laravel::Result<Json<Value>> {
    let (plane, provisioner) = plane(&user, &onboarding, &support, &id).await?;
    let Some(plane_id) = plane.plane_id.as_deref() else {
        return Err(laravel::abort_with(409, "the plane isn't set up yet: there's nothing to read"));
    };
    let signed = pasted(paste(&body)?.unwrap_or_default(), &["certificate", "ask"], "ask")?;
    let (cert, request) = (&signed["certificate"]["payload"], &signed["ask"]["payload"]);
    if cert["staff"].as_str() != Some(user.pid.to_string().as_str()) {
        return Err(laravel::abort_with(422, "this certificate is another staff member's: ask with your own"));
    }
    if request["cell"].as_str() != Some(plane.name.as_str()) || request["plane_id"].as_str() != Some(plane_id) {
        return Err(laravel::abort_with(
            422,
            format!("this ask is for another plane: run the command with --cell {} --plane {plane_id}", plane.name),
        ));
    }
    sane(cert, request)?;
    let staff_id = user.id;
    let per_hour = ASKS_PER_HOUR;
    let recent: i64 = db::query!(
        "SELECT count(*) FROM admin_audit WHERE user_id = {staff_id} AND tool = 'support.ask' \
           AND created_at > now() - interval '1 hour'"
    )
    .scalar()
    .await?
    .unwrap_or_default();
    if recent >= per_hour {
        return Err(laravel::abort_with(
            429,
            format!("at most {per_hour} asks an hour: each one goes to an owner's phone"),
        ));
    }
    let (bytes, sha) = serialised(&Value::Object(signed.clone()))?;
    // What the paste claims: the plane checks it, and its answer (`answer`, filled in after) confirms it
    let row = json!({
        "plane": plane.pid, "cell": plane.name, "plane_id": plane_id, "body_sha256": sha,
        "nonce": request["nonce"],
        "claimed": {
            "key": cert["key"], "staff_name": cert["staff_name"], "ticket": request["ticket"],
            "reason": request["reason"], "minutes": request["minutes"],
        },
    });
    let audit = audit_start(&user, "support.ask", &row).await?;
    let answer = provisioner.support_ask(&plane.name, bytes).await;
    answered(audit, &answer).await;
    let window = give(answer, &plane)?;
    tracing::info!(plane = %plane.pid, window = window.id, by = user.id, "support window asked for");
    Ok(Json(json!({ "window": window })))
}

/// `POST /api/ui/staff/planes/{id}/support-windows/{window}/close` (staff) `{signed}`: close the window early with the
/// staff member's signed close, or, with `signed` null, unsigned (the plane records it as such, and the audit row here
/// names who did it). Answers `{window}`.
pub async fn close(
    Authenticated(user): Authenticated<User>,
    onboarding: Section<Onboarding>,
    support: Section<Support>,
    Params((id, window)): Params<(String, String)>,
    Json(body): Json<Value>,
) -> laravel::Result<Json<Value>> {
    let (plane, provisioner) = plane(&user, &onboarding, &support, &id).await?;
    if !is_window_id(&window) {
        return Err(laravel::abort(404));
    }
    let signed = match paste(&body)? {
        None => None,
        Some(text) => {
            let signed = pasted(text, &["close"], "close")?;
            let request = &signed["close"]["payload"];
            if request["window"].as_str() != Some(window.as_str())
                || request["plane_id"].as_str() != plane.plane_id.as_deref()
            {
                return Err(laravel::abort_with(422, "this close is for another window: run it with this window's ID"));
            }
            Some(Value::Object(signed))
        }
    };
    let (bytes, sha) = serialised(signed.as_ref().unwrap_or(&json!({})))?;
    let row = json!({
        "plane": plane.pid, "cell": plane.name, "plane_id": plane.plane_id, "window": window,
        "signed": signed.is_some(),
        "body_sha256": sha,
        "nonce": signed.as_ref().map(|s| s["close"]["payload"]["nonce"].clone()),
    });
    let audit = audit_start(&user, "support.close", &row).await?;
    let answer = provisioner.support_close(&plane.name, &window, bytes).await;
    answered(audit, &answer).await;
    let closed = give(answer, &plane)?;
    tracing::info!(plane = %plane.pid, window = closed.id, by = user.id, signed = signed.is_some(), "support window closed");
    Ok(Json(json!({ "window": closed })))
}
