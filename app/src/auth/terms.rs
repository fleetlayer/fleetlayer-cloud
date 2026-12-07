//! The terms of service, privacy policy and data processing agreement (sc-10775). With `FLEETLAYER_TERMS_VERSION` set,
//! a signed-in person who hasn't accepted that version is asked to (`terms` in `/api/ui/me`; the app shows the three
//! links, and what changed when they accepted an earlier one) before using the app, and `POST /api/ui/terms` records
//! it: one row for them, and one for each organization they're an admin of, which they accept for. Unset, nothing is
//! asked. Where the published texts live is still to be decided, so their addresses are settings too.

use laravel::auth::Authenticated;
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::models::User;

/// The published texts and their version.
#[derive(Clone, envschema::Settings)]
#[settings(title = "Terms")]
pub struct Terms {
    /// The version people accept: a date (`2026-12-07`) or another label that changes whenever any of the three texts
    /// does. Unset, nobody is asked. Set it with the three addresses.
    #[env("FLEETLAYER_TERMS_VERSION", example = "2026-12-07")]
    pub version: Option<String>,
    /// The terms of service.
    #[env("FLEETLAYER_TERMS_URL", example = "https://fleetlayer.ai/terms")]
    pub terms_url: Option<String>,
    /// The privacy policy.
    #[env("FLEETLAYER_PRIVACY_URL", example = "https://fleetlayer.ai/privacy")]
    pub privacy_url: Option<String>,
    /// The data processing agreement.
    #[env("FLEETLAYER_DPA_URL", example = "https://fleetlayer.ai/dpa")]
    pub dpa_url: Option<String>,
    /// What changed since earlier versions, shown to someone who accepted one.
    #[env("FLEETLAYER_TERMS_CHANGES_URL", example = "https://fleetlayer.ai/changelog")]
    pub changes_url: Option<String>,
}

impl Terms {
    /// The version, when set (not blank).
    #[must_use]
    pub fn current(&self) -> Option<&str> {
        self.version.as_deref().map(str::trim).filter(|v| !v.is_empty())
    }

    /// At boot: a version needs the three addresses.
    ///
    /// # Errors
    /// The settings missing.
    pub fn check(&self) -> laravel::Result<()> {
        let blank = |u: &Option<String>| u.as_deref().is_none_or(|u| u.trim().is_empty());
        if self.current().is_some() && [&self.terms_url, &self.privacy_url, &self.dpa_url].into_iter().any(blank) {
            return Err(laravel::Error::msg(
                "FLEETLAYER_TERMS_VERSION needs FLEETLAYER_TERMS_URL, FLEETLAYER_PRIVACY_URL and FLEETLAYER_DPA_URL",
            ));
        }
        Ok(())
    }
}

pub fn routes(route: &mut Router) {
    route.post("/api/ui/terms", accept);
}

/// `terms` in `/api/ui/me`: null when no version is set; otherwise the links, whether `user_id` accepted this
/// version, and the newest other version they accepted (`accepted_before`), so the app can say what changed.
///
/// # Errors
/// On a database error.
pub async fn for_me(user_id: i64) -> laravel::Result<Value> {
    let config = laravel::config();
    let terms = config.section::<Terms>();
    let Some(version) = terms.current() else { return Ok(Value::Null) };
    let row = db::query!(
        "SELECT EXISTS (SELECT 1 FROM terms_acceptances WHERE user_id = {user_id} AND organization_id IS NULL \
           AND version = {version}) AS accepted, \
         (SELECT version FROM terms_acceptances WHERE user_id = {user_id} AND organization_id IS NULL \
           AND version <> {version} ORDER BY accepted_at DESC LIMIT 1) AS before"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::Error::msg("no terms row"))?;
    Ok(json!({
        "version": version,
        "terms_url": terms.terms_url, "privacy_url": terms.privacy_url, "dpa_url": terms.dpa_url,
        "changes_url": terms.changes_url,
        "accepted": row.try_get::<bool>("accepted")?,
        "accepted_before": row.try_get::<Option<String>>("before")?,
    }))
}

/// Records `user_id`'s acceptance of `version`, for themselves and each organization they're an admin of, once each.
///
/// # Errors
/// On a database error.
pub async fn record(user_id: i64, version: &str) -> laravel::Result<()> {
    db::query!(
        "INSERT INTO terms_acceptances (user_id, organization_id, version) \
         SELECT {user_id}, NULL, {version} WHERE NOT EXISTS (SELECT 1 FROM terms_acceptances \
           WHERE user_id = {user_id} AND organization_id IS NULL AND version = {version}) \
         UNION ALL \
         SELECT {user_id}, m.organization_id, {version} FROM memberships m WHERE m.user_id = {user_id} \
           AND m.role = 'admin' AND NOT EXISTS (SELECT 1 FROM terms_acceptances t WHERE t.user_id = {user_id} \
             AND t.organization_id = m.organization_id AND t.version = {version})"
    )
    .insert()
    .await?;
    Ok(())
}

#[laravel::input]
#[validate(authenticated)]
pub struct AcceptInput {
    /// The version the person read: it must still be the current one.
    #[validate(required)]
    version: String,
}

/// `POST /api/ui/terms`: accept the current version. 409 when it changed since the page loaded; 404 when none is set.
pub async fn accept(
    Authenticated(user): Authenticated<User>,
    Valid(p): Valid<AcceptInput>,
) -> laravel::Result<Json<Value>> {
    let current = laravel::config().section::<Terms>().current().map(str::to_string);
    let Some(current) = current else { return Err(laravel::abort(404)) };
    if p.version.trim() != current {
        return Err(laravel::abort_with(409, "the terms changed while the page was open: reload to read them"));
    }
    record(user.id, &current).await?;
    Ok(Json(json!({ "ok": true })))
}
