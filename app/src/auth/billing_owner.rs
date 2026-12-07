//! Each organization's billing owner (sc-9501): the member who looks after the bill. They manage billing (plans,
//! payment methods, invoices, the billing email) whatever their role, and billing emails go to them unless the
//! organization set a billing email. Admins also manage billing, as before.
//!
//! The organization's creator starts as its billing owner. Only the billing owner hands the role to another member
//! (`PUT /api/ui/orgs/{org}/billing-owner`); when they can't (they've gone quiet, left the company), staff hand it on
//! after checking with the admins (`org:set-billing-owner`, written to `admin_audit`, and the old owner is emailed).
//! A named billing owner can't be removed, demoted by someone else, or leave, until someone else has it, so an
//! organization always has someone answerable for its bill (sc-10760). With nobody named (the owner's account
//! went, or an organization from before the role), its first admin is the billing owner.
//!
//! Hosted Fleetlayer's later rules hang on this role: the billing owner can stop future charges with their login
//! alone, while anything destructive needs a device signature (sc-9503).

use laravel::auth::Authenticated;
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use super::Role;
use crate::models::User;

pub fn routes(route: &mut Router) {
    route.put("/api/ui/orgs/{org}/billing-owner", update);
}

/// Organization `org_id`'s billing owner: their user ID.
///
/// # Errors
/// On a database error.
pub async fn of(org_id: i64) -> laravel::Result<Option<i64>> {
    // The named one while they're still a member, else the first admin
    db::query!(
        "SELECT COALESCE((SELECT o.billing_owner_id FROM organizations o JOIN memberships bm \
           ON bm.organization_id = o.id AND bm.user_id = o.billing_owner_id WHERE o.id = {org_id}), \
         (SELECT am.user_id FROM memberships am WHERE am.organization_id = {org_id} AND am.role = 'admin' \
           ORDER BY am.id LIMIT 1))"
    )
    .scalar::<Option<i64>>()
    .await
    .map(Option::flatten)
}

/// The billing owner organization `org_id` named, if they're still a member (no fallback to its first admin).
///
/// # Errors
/// On a database error.
pub async fn named(org_id: i64) -> laravel::Result<Option<i64>> {
    db::query!(
        "SELECT o.billing_owner_id FROM organizations o JOIN memberships m \
           ON m.organization_id = o.id AND m.user_id = o.billing_owner_id WHERE o.id = {org_id}"
    )
    .scalar::<Option<i64>>()
    .await
    .map(Option::flatten)
}

/// Whether someone with `role` (if any) in organization `org_id` may manage its billing: an admin, or its billing
/// owner.
///
/// # Errors
/// On a database error.
pub async fn may_manage(user_id: i64, role: Option<Role>, org_id: i64) -> laravel::Result<bool> {
    Ok(match role {
        Some(Role::Admin) => true,
        Some(_) => of(org_id).await? == Some(user_id),
        None => false,
    })
}

#[laravel::input]
#[validate(authenticated)]
pub struct OwnerInput {
    /// The member's ID (their user pid).
    #[validate(required)]
    member: String,
}

/// `PUT /api/ui/orgs/{org}/billing-owner` (the billing owner): hand the role to another member.
pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(org): Params<String>,
    Valid(p): Valid<OwnerInput>,
) -> laravel::Result<Json<Value>> {
    let (org_id, _, role) = super::invitations::org_role(&user, &org).await?;
    let pid = laravel::str::Uuid::parse_str(&p.member).map(|u| u.to_string()).map_err(|_| laravel::abort(404))?;
    let user_id = user.id;
    // The organization's row locked, as a leave or removal locks it (sc-10824): the owner and the member are judged as
    // they are when the hand-over is written, never a member who left in between
    let outcome = db::transaction(async |tx| {
        let owner: Option<i64> = db::query!(
            tx,
            "SELECT COALESCE((SELECT bm.user_id FROM memberships bm WHERE bm.organization_id = o.id \
               AND bm.user_id = o.billing_owner_id), (SELECT am.user_id FROM memberships am \
               WHERE am.organization_id = o.id AND am.role = 'admin' ORDER BY am.id LIMIT 1)) \
             FROM organizations o WHERE o.id = {org_id} FOR UPDATE OF o"
        )
        .scalar::<Option<i64>>()
        .await?
        .flatten();
        if owner != Some(user_id) {
            return Ok(Err((403, "only the billing owner hands the billing on")));
        }
        let member: Option<i64> = db::query!(
            tx,
            "SELECT m.user_id FROM memberships m JOIN users u ON u.id = m.user_id \
             WHERE m.organization_id = {org_id} AND u.pid = {pid}::uuid"
        )
        .scalar()
        .await?;
        let Some(member) = member else { return Ok(Err((422, "the billing owner must be a member"))) };
        db::query!(tx, "UPDATE organizations SET billing_owner_id = {member}, updated_at = now() WHERE id = {org_id}")
            .update()
            .await?;
        Ok(Ok(()))
    })
    .await?;
    outcome.map_err(|(status, why)| laravel::abort_with(status, why))?;
    Ok(Json(json!({ "members": super::memberships::members_json(org_id, role == Role::Admin, user.id).await? })))
}
