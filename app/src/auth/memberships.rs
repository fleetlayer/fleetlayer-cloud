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
    match change_member(org_id, user.id, None, user.id).await? {
        Changed::Done => {}
        Changed::LastAdmin => {
            return Err(laravel::abort_with(422, "you're its only admin: make someone else an admin first"));
        }
        Changed::BillingOwner => {
            return Err(laravel::abort_with(
                422,
                "you're the billing owner: hand the billing on to someone else first",
            ));
        }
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

/// Change (`Some(role)`) or remove (`None`) a membership, unless that would leave the organization without an admin.
/// Someone who stops being an admin loses the pending invitations they sent; someone removed, those sent to them.
/// The organization's row is locked first, then its admin memberships: two admins demoting or removing each other at
/// once can't both succeed, and neither can a hand-over of the billing racing its new owner's leaving (sc-10824).
/// Refused when it would leave no admin, or would remove the named billing owner or change their role for them (`by`
/// is who asks).
pub(super) async fn change_member(org_id: i64, member: i64, role: Option<Role>, by: i64) -> laravel::Result<Changed> {
    db::transaction(async |tx| {
        let owner: Option<i64> = db::query!(
            tx,
            "SELECT o.billing_owner_id FROM organizations o WHERE o.id = {org_id} AND EXISTS (SELECT 1 FROM memberships \
               m WHERE m.organization_id = o.id AND m.user_id = o.billing_owner_id) FOR UPDATE OF o"
        )
        .scalar::<Option<i64>>()
        .await?
        .flatten();
        if owner == Some(member) && (role.is_none() || by != member) {
            return Ok(Changed::BillingOwner);
        }
        let admins = db::query!(
            tx,
            "SELECT user_id FROM memberships WHERE organization_id = {org_id} AND role = 'admin' FOR UPDATE"
        )
        .select()
        .await?;
        let others = admins.iter().filter(|r| r.try_get::<i64>("user_id").is_ok_and(|id| id != member)).count();
        if role != Some(Role::Admin) && others == 0 {
            return Ok(Changed::LastAdmin);
        }
        if role != Some(Role::Admin) {
            // No longer an admin: what they sent while they were goes with it, and on removal so does what was sent
            // to them (sc-10758)
            let removed = role.is_none();
            db::query!(
                tx,
                "DELETE FROM invitations WHERE organization_id = {org_id} AND accepted_at IS NULL \
                   AND (invited_by = {member} OR ({removed} AND for_user_id = {member}))"
            )
            .delete()
            .await?;
        }
        match role {
            Some(role) => {
                let role_name = role.as_str();
                db::query!(
                    tx,
                    "UPDATE memberships SET role = {role_name}, updated_at = now() \
                     WHERE organization_id = {org_id} AND user_id = {member}"
                )
                .update()
                .await?;
            }
            None => {
                db::query!(tx, "DELETE FROM memberships WHERE organization_id = {org_id} AND user_id = {member}")
                    .delete()
                    .await?;
            }
        }
        Ok(Changed::Done)
    })
    .await
}

/// What [`change_member`] did.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Changed {
    Done,
    /// It would have left no admin.
    LastAdmin,
    /// It would have removed the named billing owner, or changed their role for them.
    BillingOwner,
}

/// [`Changed`] as the answer: 422 with what to do first unless it was done.
///
/// # Errors
/// The refusal.
pub(super) fn changed(outcome: Changed) -> laravel::Result<()> {
    match outcome {
        Changed::Done => Ok(()),
        Changed::LastAdmin => Err(laravel::abort_with(422, "the organization needs another admin first")),
        Changed::BillingOwner => Err(laravel::abort_with(422, "make someone else the billing owner first")),
    }
}
