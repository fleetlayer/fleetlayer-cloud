//! Asking for a hosted control plane (sc-9535): the app's getting-started page picks the plane's name (its address,
//! `<name>.fleetlayer.cloud`) and region, and this records the request. Nothing here starts a plane: the cell manager
//! does (sc-9505), through the customer API (sc-9504), and moves the row's `state` on.
//!
//! Only while `FLEETLAYER_ONBOARDING` is on; off, every route here is a 404.
//!
//! - `GET /api/ui/orgs/{org}/planes`: the organization's planes, for a member, and whether this person may ask for one.
//! - `GET /api/ui/plane-names/{name}`: whether a name is free, and what's wrong with it if it can't be one.
//! - `POST /api/ui/orgs/{org}/planes`: an admin asks for the organization's plane. One per organization for now.
//! - `PUT /api/ui/orgs/{org}/plane-choice`: an admin says the organization runs its own plane (or no longer does), so
//!   the app stops (or starts again) offering to set up a hosted one.
//! - `GET /api/ui/orgs/{org}/planes/{id}`: one plane, for a member.
//! - `POST /api/ui/orgs/{org}/planes/{id}/setup-code`: the admin who asked for a running plane (any admin, once they
//!   aren't one) gets a new setup code for it while its owner hasn't set it up yet, to give the Fleetlayer app with the
//!   plane's address. Each replaces the one before, and the app
//!   never stores it (`crate::plane_setup`).
//! - `GET /api/ui/staff/planes` and `DELETE /api/ui/staff/planes/{id}`: staff see every plane asked for and release a
//!   name someone holds without a running plane behind it, recorded in `admin_audit`. While sign-up is invite-only
//!   that, with the reserved names, is how a squatted name is handled.
//!
//! The customer API (sc-9504) offers the same with a personal token, on the API host: `GET` and `POST
//! /api/v1/orgs/{org}/planes`, `GET /api/v1/orgs/{org}/planes/{id}`, and `DELETE` on it, which is refused until the
//! gate's device chains exist: deleting a plane needs a device's signature, never the login alone (design §2).
//!
//! Asking for a plane needs the organization in good standing (in its trial or paid up, `billing::standing`). A deleted
//! plane's row stays (`deleted_at`), left out of everything here but the staff list; its name is free again only if
//! its cell was never asked for (`sent_at`).

use laravel::auth::Authenticated;
use laravel::config::Section;
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::auth::Role;
use crate::config::{Config, Onboarding};
use crate::models::User;

pub fn routes(route: &mut Router) {
    route.get("/api/ui/orgs/{org}/planes", list);
    route.post("/api/ui/orgs/{org}/planes", create);
    route.get("/api/ui/orgs/{org}/planes/{id}", show);
    route.post("/api/ui/orgs/{org}/planes/{id}/setup-code", crate::plane_setup::setup_code);
    route.get("/api/ui/plane-names/{name}", name_check);
    route.put("/api/ui/orgs/{org}/plane-choice", choose);
    route.get("/api/ui/staff/planes", crate::plane_staff::staff_list);
    route.delete("/api/ui/staff/planes/{id}", crate::plane_staff::staff_release);
    crate::support_staff::routes(route);
}

/// The domain plane names are kept under, before their cells run.
pub const DOMAIN: &str = "fleetlayer.cloud";

/// A plane's address as people see it (sc-10918): the host of the address its cell publishes (`api_url`) once it runs,
/// and before that the name it's kept under, where it starts (`<name>.fleetlayer.cloud`). Once a cell runs, the zone
/// comes from the cells' settings alone.
pub(crate) fn address(name: &str, api_url: Option<&str>) -> String {
    api_url
        .and_then(|u| u.strip_prefix("https://"))
        .and_then(|rest| rest.split('/').next())
        .filter(|host| !host.is_empty())
        .map_or_else(|| format!("{name}.{DOMAIN}"), str::to_string)
}

/// Regions a plane can run in, as `(key, label)`.
pub const REGIONS: &[(&str, &str)] = &[("eu", "EU (Germany)")];

/// The shortest and longest name.
pub const MIN_NAME: usize = 3;
pub const MAX_NAME: usize = 40;

/// Names no plane can take: ours, and ones that would read as ours, or that mail clients and servers look up (a plane
/// at `mta-sts` could set the domain's mail policy). The provisioner keeps the same list (fleetlayer-cells'
/// `RESERVED`, hosted ingress): a name added here goes there too.
pub const RESERVED_NAMES: &[&str] = &[
    "abuse",
    "account",
    "accounts",
    "admin",
    "api",
    "app",
    "assets",
    "auth",
    "autoconfig",
    "autodiscover",
    "billing",
    "bimi",
    "blog",
    "cdn",
    "cloud",
    "console",
    "control",
    // dash and hooks: the wildcard records *.dash and *.hooks make each name exist in DNS, so the plain wildcard no
    // longer covers dash.fleetlayer.cloud or hooks.fleetlayer.cloud (RFC 4592): a plane by either name would never resolve.
    "dash",
    "dashboard",
    "demo",
    "dev",
    "dns",
    "docs",
    "email",
    "fleetlayer",
    "ftp",
    "help",
    "hooks",
    "hostmaster",
    "imap",
    "internal",
    "login",
    "mail",
    "mta-sts",
    "mx",
    "ns",
    "ns1",
    "ns2",
    "ns3",
    "pages",
    "pop",
    "postmaster",
    "push",
    "root",
    "security",
    "signin",
    "signup",
    "smtp",
    "staff",
    "staging",
    "static",
    "status",
    "support",
    "test",
    "webmail",
    "webmaster",
    "www",
];

/// What's wrong with `name` as a plane's name, or `None` when it can be one (taken or not).
#[must_use]
pub fn name_problem(name: &str) -> Option<String> {
    let len = name.len();
    if !(MIN_NAME..=MAX_NAME).contains(&len) {
        return Some(format!("a name is {MIN_NAME} to {MAX_NAME} characters"));
    }
    if !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        return Some("a name uses lowercase letters, digits and dashes".into());
    }
    if !name.as_bytes()[0].is_ascii_lowercase() {
        return Some("a name starts with a letter".into());
    }
    if name.ends_with('-') || name.contains("--") {
        return Some("a name can't end with a dash or have two in a row".into());
    }
    if RESERVED_NAMES.contains(&name) {
        return Some("that name is reserved".into());
    }
    None
}

pub(crate) fn enabled(onboarding: &Onboarding) -> laravel::Result<()> {
    if onboarding.enabled { Ok(()) } else { Err(laravel::abort(404)) }
}

/// The organization's planes that aren't deleted, oldest first; with `pid`, only that one. `viewer` is the person
/// asking, for `setup.codes_by.you`.
pub(crate) async fn planes_json(org_id: i64, pid: Option<&str>, viewer: i64) -> laravel::Result<Vec<Value>> {
    let suspend_days = crate::billing::lapse::SUSPEND_DAYS;
    db::query!(
        "SELECT p.pid::text AS id, p.name, p.region, p.state, p.plane_id, p.waiting_for_owner, p.has_root, p.own_policy, \
           p.api_url, p.hooks_url, p.dashboard_url, c.name AS codes_by, c.id = {viewer} AS codes_yours, \
           to_char(p.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at, \
           p.unpaid_suspended_at IS NOT NULL AS unpaid, p.problem, \
           to_char(p.purge_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS purge_at, \
           to_char((o.lapsed_at + make_interval(days => {suspend_days}::int)) AT TIME ZONE 'UTC', \
             'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS stops_at \
         FROM planes p JOIN organizations o ON o.id = p.organization_id LEFT JOIN LATERAL (SELECT u.id, u.name FROM users u \
             JOIN memberships m ON m.user_id = u.id AND m.organization_id = p.organization_id AND m.role = 'admin' \
             WHERE u.id = p.created_by) c ON true \
         WHERE p.organization_id = {org_id} AND p.deleted_at IS NULL \
           AND ({pid}::text IS NULL OR p.pid::text = {pid}) ORDER BY p.id"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        let name: String = r.try_get("name")?;
        let api_url: Option<String> = r.try_get("api_url")?;
        Ok(json!({
            "id": r.try_get::<String>("id")?,
            "address": address(&name, api_url.as_deref()),
            // Its own https address, once it runs: what its setup commands and phone link use
            "api_url": api_url,
            "name": name,
            "region": r.try_get::<String>("region")?,
            "state": r.try_get::<String>("state")?,
            "created_at": r.try_get::<String>("created_at")?,
            "hooks_url": r.try_get::<Option<String>>("hooks_url")?,
            "dashboard_url": r.try_get::<Option<String>>("dashboard_url")?,
            // What the cells sync last saw wrong: `slow` or `lost` (`crate::cells::sync`); null when nothing is
            "problem": r.try_get::<Option<String>>("problem")?,
            "setup": {
                "plane_id": r.try_get::<Option<String>>("plane_id")?,
                "waiting_for_owner": r.try_get::<bool>("waiting_for_owner")?,
                "has_root": r.try_get::<bool>("has_root")?,
                "own_policy": r.try_get::<bool>("own_policy")?,
                // Who may get its setup codes: whoever asked for it, while they're an admin; null: any admin
                "codes_by": r.try_get::<Option<String>>("codes_by")?.map(|name| -> laravel::Result<Value> {
                    Ok(json!({ "name": name, "you": r.try_get::<Option<bool>>("codes_yours")?.unwrap_or(false) }))
                }).transpose()?,
            },
            // Its organization lapsed (`crate::billing::lapse`): when it stops, or that it's stopped for payment and
            // when its data goes; null otherwise
            "lapse": if r.try_get::<bool>("unpaid")? {
                json!({ "suspended": true, "purge_at": r.try_get::<Option<String>>("purge_at")? })
            } else {
                r.try_get::<Option<String>>("stops_at")?
                    .map_or(Value::Null, |stops_at| json!({ "suspended": false, "stops_at": stops_at }))
            },
        }))
    })
    .collect()
}

/// Why a plane wasn't made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Not an admin of the organization (403).
    NotAdmin,
    /// The trial is over and there's no plan (402).
    Lapsed,
    /// In the trial, whose one plane this organization has, or another of its creator's (402).
    TrialPlaneTaken(String),
    /// A name or region it can't take (422).
    Invalid(String),
    /// The name is taken, or the organization has its plane (409).
    Conflict(&'static str),
}

impl Refused {
    #[must_use]
    pub fn status(&self) -> u16 {
        match self {
            Self::NotAdmin => 403,
            Self::Lapsed | Self::TrialPlaneTaken(_) => 402,
            Self::Invalid(_) => 422,
            Self::Conflict(_) => 409,
        }
    }

    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::NotAdmin => "only admins can ask for the organization's plane".into(),
            Self::Lapsed => "the organization's trial is over: choose a plan on the billing page first".into(),
            Self::TrialPlaneTaken(org) => {
                format!("Your trial includes one hosted plane, and {org} has it. Choose a plan here to add another.")
            }
            Self::Invalid(m) => m.clone(),
            Self::Conflict(m) => (*m).into(),
        }
    }
}

/// `user` asks for organization `org_id`'s plane (`role` is theirs there): recorded as `requested`, for the cell
/// manager to start. One per organization for now.
///
/// # Errors
/// On a database error; `Ok(Err(..))` when refused.
pub async fn request_plane(
    user: &User,
    org_id: i64,
    role: Role,
    name: &str,
    region: &str,
) -> laravel::Result<Result<Value, Refused>> {
    if role < Role::Admin {
        return Ok(Err(Refused::NotAdmin));
    }
    let org = crate::models::Organization::find_or_fail(org_id).await?;
    let standing = crate::billing::standing(&org, laravel::now().timestamp());
    if !standing.in_good_standing() {
        return Ok(Err(Refused::Lapsed));
    }
    let name = name.trim().to_string();
    if let Some(problem) = name_problem(&name) {
        return Ok(Err(Refused::Invalid(problem)));
    }
    if !REGIONS.iter().any(|(key, _)| *key == region) {
        return Ok(Err(Refused::Invalid("that region isn't offered".into())));
    }
    let user_id = user.id;
    let created = db::transaction(async |tx| {
        // One request at a time per organization: the lock makes a second, concurrent one wait and then see the first.
        db::query!(tx, "SELECT id FROM organizations WHERE id = {org_id} FOR UPDATE").scalar::<i64>().await?;
        let has: Option<i64> =
            db::query!(tx, "SELECT id FROM planes WHERE organization_id = {org_id} AND deleted_at IS NULL LIMIT 1")
                .scalar()
                .await?;
        if has.is_some() {
            return Ok(Err(Refused::Conflict("the organization already has its plane")));
        }
        // Under the creator's lock too, so their other organizations' requests can't both take the trial's plane
        if standing == crate::billing::Standing::Trial
            && let Some(other) = crate::billing::trial_plane_elsewhere(tx, org_id).await?
        {
            return Ok(Err(Refused::TrialPlaneTaken(other)));
        }
        let pid: Option<String> = db::query!(
            tx,
            "INSERT INTO planes (pid, organization_id, name, region, created_by) \
             VALUES (gen_random_uuid(), {org_id}, {name}, {region}, {user_id}) \
             ON CONFLICT (name) WHERE deleted_at IS NULL OR sent_at IS NOT NULL DO NOTHING RETURNING pid::text"
        )
        .scalar()
        .await?;
        Ok(pid.ok_or(Refused::Conflict("that name is taken")))
    })
    .await?;
    let pid = match created {
        Ok(pid) => pid,
        Err(refused) => return Ok(Err(refused)),
    };
    tracing::info!(org_id, plane = %pid, by = user_id, "plane requested");
    let plane = planes_json(org_id, Some(&pid), user_id).await?.into_iter().next().unwrap_or(Value::Null);
    Ok(Ok(plane))
}

/// `GET /api/ui/orgs/{org}/planes`.
pub async fn list(
    Authenticated(user): Authenticated<User>,
    onboarding: Section<Onboarding>,
    config: Section<Config>,
    Params(org): Params<String>,
) -> laravel::Result<Json<Value>> {
    enabled(&onboarding)?;
    let (org_id, _, role) = crate::auth::invitations::org_role(&user, &org).await?;
    let planes = planes_json(org_id, None, user.id).await?;
    // Hosted planes start once a provisioner is set: the cells sync asks for a kept name within a minute
    let open = config.cells.url.as_deref().is_some_and(|url| !url.trim().is_empty());
    let self_hosted: bool = db::query!("SELECT self_hosted_at IS NOT NULL FROM organizations WHERE id = {org_id}")
        .scalar()
        .await?
        .unwrap_or(false);
    Ok(Json(json!({
        "planes": planes,
        // One plane per organization for now, asked for by an admin
        "can_create": role == Role::Admin && planes.is_empty(),
        "self_hosted": self_hosted,
        "hosted_open": open,
        "domain": DOMAIN,
        "regions": REGIONS.iter().map(|(key, label)| json!({ "key": key, "label": label })).collect::<Vec<_>>(),
    })))
}

/// `GET /api/ui/plane-names/{name}`: `{available, problem}`.
pub async fn name_check(
    Authenticated(_user): Authenticated<User>,
    onboarding: Section<Onboarding>,
    Params(name): Params<String>,
) -> laravel::Result<Json<Value>> {
    enabled(&onboarding)?;
    if let Some(problem) = name_problem(&name) {
        return Ok(Json(json!({ "available": false, "problem": problem })));
    }
    let taken: Option<i64> =
        db::query!("SELECT id FROM planes WHERE name = {name} AND (deleted_at IS NULL OR sent_at IS NOT NULL)")
            .scalar()
            .await?;
    Ok(Json(json!({
        "available": taken.is_none(),
        "problem": taken.map(|_| "that name is taken"),
    })))
}

#[laravel::input]
#[validate(authenticated)]
pub struct CreateInput {
    #[validate(required, max_length(60))]
    name: String,
    #[validate(required, max_length(20))]
    region: String,
}

/// `POST /api/ui/orgs/{org}/planes`: the organization's plane, `requested`. 403 for a member who isn't an admin, 402
/// once the trial is over without a plan, 422 for a name or region it refuses, 409 for a name that's taken or an
/// organization that has its plane.
pub async fn create(
    Authenticated(user): Authenticated<User>,
    onboarding: Section<Onboarding>,
    Params(org): Params<String>,
    Valid(p): Valid<CreateInput>,
) -> laravel::Result<Json<Value>> {
    enabled(&onboarding)?;
    let (org_id, _, role) = crate::auth::invitations::org_role(&user, &org).await?;
    match request_plane(&user, org_id, role, &p.name, &p.region).await? {
        Ok(plane) => Ok(Json(json!({ "plane": plane }))),
        Err(refused) => Err(laravel::abort_with(refused.status(), refused.message())),
    }
}

/// `GET /api/ui/orgs/{org}/planes/{id}`: one of the organization's planes, for a member.
pub async fn show(
    Authenticated(user): Authenticated<User>,
    onboarding: Section<Onboarding>,
    Params((org, id)): Params<(String, String)>,
) -> laravel::Result<Json<Value>> {
    enabled(&onboarding)?;
    let (org_id, _, _) = crate::auth::invitations::org_role(&user, &org).await?;
    let pid = laravel::str::Uuid::parse_str(&id).map_err(|_| laravel::abort(404))?.to_string();
    let plane =
        planes_json(org_id, Some(&pid), user.id).await?.into_iter().next().ok_or_else(|| laravel::abort(404))?;
    Ok(Json(json!({ "plane": plane })))
}

#[laravel::input]
#[validate(authenticated)]
pub struct ChoiceInput {
    self_hosted: bool,
}

/// `PUT /api/ui/orgs/{org}/plane-choice`: `{self_hosted}`. 403 for a member who isn't an admin; 409 for self-hosted
/// once the organization has asked for a hosted plane.
pub async fn choose(
    Authenticated(user): Authenticated<User>,
    onboarding: Section<Onboarding>,
    Params(org): Params<String>,
    Valid(p): Valid<ChoiceInput>,
) -> laravel::Result<Json<Value>> {
    enabled(&onboarding)?;
    let (org_id, _, role) = crate::auth::invitations::org_role(&user, &org).await?;
    if role < Role::Admin {
        return Err(laravel::abort_with(403, "only admins choose where the organization's plane runs"));
    }
    let self_hosted = p.self_hosted;
    if self_hosted {
        let has: Option<i64> =
            db::query!("SELECT id FROM planes WHERE organization_id = {org_id} AND deleted_at IS NULL LIMIT 1")
                .scalar()
                .await?;
        if has.is_some() {
            return Err(laravel::abort_with(409, "the organization has asked for a hosted plane"));
        }
    }
    db::query!(
        "UPDATE organizations SET self_hosted_at = CASE WHEN {self_hosted}::boolean THEN COALESCE(self_hosted_at, now()) END, \
           updated_at = now() WHERE id = {org_id}"
    )
    .update()
    .await?;
    Ok(Json(json!({ "self_hosted": self_hosted })))
}
