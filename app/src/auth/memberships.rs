//! Memberships of organizations: made at sign-up (`source = created`), by an invitation or by staff. From Fleetlayer
//! (Apache-2.0, changed: the memberships that followed repository permissions are gone; members leave on their own).
//!
//! `POST /api/ui/orgs/{org}/leave`: any member leaves, except its billing owner (who hands the billing on first) and
//! its last admin (sc-10760).

use laravel::auth::Authenticated;
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use super::Role;
use crate::models::User;

pub fn routes(route: &mut Router) {
    route.post("/api/ui/orgs/{org}/leave", leave);
}

/// An organization's members, admins first then by name, with their GitHub logins (a Google identity's login is its
/// address, so it's left out), which one is the billing owner and which is `viewer` (`you`); emails only for its
/// admins.
///
/// # Errors
/// On a database error.
pub async fn members_json(org_id: i64, with_emails: bool, viewer: i64) -> laravel::Result<Vec<Value>> {
    let owner = super::billing_owner::of(org_id).await?;
    let rows = db::query!(
        "SELECT json_build_object('id', u.pid, 'name', u.name, 'billing_owner', u.id = {owner}, 'you', u.id = {viewer}, \
           'email', CASE WHEN {with_emails} THEN u.email END, 'avatar_url', u.avatar_url, \
           'login', (SELECT login FROM identities WHERE user_id = u.id AND forge = 'github' ORDER BY id LIMIT 1), \
           'identities', COALESCE((SELECT json_agg(json_build_object('forge', forge, 'login', login) ORDER BY id) \
              FROM identities WHERE user_id = u.id AND forge = 'github'), '[]'::json), \
           'role', m.role, 'source', m.source, \
           'since', to_char(m.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'))::text AS j \
         FROM memberships m JOIN users u ON u.id = m.user_id WHERE m.organization_id = {org_id} \
         ORDER BY CASE m.role WHEN 'admin' THEN 0 WHEN 'member' THEN 1 ELSE 2 END, u.name"
    )
    .select()
    .await?;
    rows.iter().map(|r| json_of(&r.try_get::<String>("j")?)).collect()
}

fn json_of(text: &str) -> laravel::Result<Value> {
    super::invitations::json_of(text)
}

/// `POST /api/ui/orgs/{org}/leave`: leave the organization. 422 for its billing owner, who hands the billing on
/// first, and for its last admin, who makes someone else an admin first.
pub async fn leave(
    Authenticated(user): Authenticated<User>,
    Params(org): Params<String>,
) -> laravel::Result<Json<Value>> {
    let (org_id, _, _) = super::invitations::org_role(&user, &org).await?;
    if super::billing_owner::of(org_id).await? == Some(user.id) {
        return Err(laravel::abort_with(422, "you're the billing owner: hand the billing on to someone else first"));
    }
    if !super::invitations::change_member(org_id, user.id, None).await? {
        return Err(laravel::abort_with(422, "you're its only admin: make someone else an admin first"));
    }
    tracing::info!(org_id, user = user.id, "left an organization");
    Ok(Json(json!({ "ok": true })))
}

/// A membership was added, changed or removed (role `None`), for the member's notice.
#[derive(laravel::event::Event, Clone, Debug)]
pub struct MembershipChanged {
    pub organization_id: i64,
    pub user_id: i64,
    pub role: Option<Role>,
    /// When the membership changed (milliseconds), fixed at dispatch: the notice's dedupe key, so a retried listener
    /// doesn't send it twice.
    pub changed_at: i64,
}

impl MembershipChanged {
    #[must_use]
    pub fn now(organization_id: i64, user_id: i64, role: Option<Role>) -> Self {
        Self { organization_id, user_id, role, changed_at: laravel::now().timestamp().as_millisecond() }
    }
}
