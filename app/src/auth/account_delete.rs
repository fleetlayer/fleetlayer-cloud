//! A person deletes their own account (`DELETE /api/ui/me`, sc-10770), typing its email address to confirm. They
//! leave every organization, and those only they belonged to are deleted with it, their own included; each must be
//! one [`super::org_delete::blocked_for`] allows (no live subscription, no plane sent to the provisioner). Refused
//! while they're the billing owner or the only admin of an organization with other members, saying what to do first.
//!
//! The row is emptied at once: a new pid (so no session or token finds it), no name, address, avatar or answers; its
//! sign-ins, tokens, CLI sign-ins and sessions go. It's deleted at `purge_at` ([`PURGE_DAYS`] later) by the hourly prune
//! (`crate::retention`), taking its outbox rows; `admin_audit` keeps the deletion (the old pid) to apply it again after
//! a restore. The address it had gets an email saying so.

use laravel::auth::{Auth, Authenticated};
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::models::User;
use crate::notify::{self, Kind, To};

/// Days from the deletion to the purge. The privacy policy states it.
pub const PURGE_DAYS: i32 = 30;

pub fn routes(route: &mut Router) {
    route.delete("/api/ui/me", delete);
}

/// Why `user_id` can't delete their account yet, one line per organization in the way, and the organizations that
/// would go with it. Locks their organizations' rows, so nobody joins one between the check and the delete.
///
/// # Errors
/// On a database error.
pub async fn blockers(tx: &mut db::AnyTransaction<'_>, user_id: i64) -> laravel::Result<(Vec<String>, Vec<i64>)> {
    // Locked first, then read in a statement of its own: one that waited for a joining member's insert would judge
    // the memberships by the snapshot it started with, and miss them
    db::query!(
        tx,
        "SELECT o.id FROM organizations o JOIN memberships m ON m.organization_id = o.id \
         WHERE m.user_id = {user_id} ORDER BY o.id FOR UPDATE OF o"
    )
    .select()
    .await?;
    let rows = db::query!(
        tx,
        "SELECT o.id, o.name, m.role, \
           EXISTS (SELECT 1 FROM memberships x WHERE x.organization_id = o.id AND x.user_id <> {user_id}) AS others, \
           EXISTS (SELECT 1 FROM memberships x WHERE x.organization_id = o.id AND x.user_id <> {user_id} \
             AND x.role = 'admin') AS other_admins, \
           COALESCE(COALESCE((SELECT bm.user_id FROM memberships bm WHERE bm.organization_id = o.id \
             AND bm.user_id = o.billing_owner_id), (SELECT am.user_id FROM memberships am \
             WHERE am.organization_id = o.id AND am.role = 'admin' ORDER BY am.id LIMIT 1)) = {user_id}, false) AS owner \
         FROM memberships m JOIN organizations o ON o.id = m.organization_id \
         WHERE m.user_id = {user_id} ORDER BY o.name"
    )
    .select()
    .await?;
    let (mut why, mut sole) = (Vec::new(), Vec::new());
    for row in rows {
        let (id, name) = (row.try_get::<i64>("id")?, row.try_get::<String>("name")?);
        let admin = row.try_get::<String>("role")? == "admin";
        if !row.try_get::<bool>("others")? {
            match super::org_delete::blocked_for(tx, id, true, user_id).await? {
                Some(reason) => why.push(format!("{name} would be deleted with it, but {reason}")),
                None => sole.push(id),
            }
        } else if row.try_get::<bool>("owner")? || (admin && !row.try_get::<bool>("other_admins")?) {
            // The billing owner as `billing_owner::of` reads it: the named one, else the first admin
            why.push(if row.try_get::<bool>("owner")? {
                format!("you're the billing owner of {name}: hand the billing on to another member first")
            } else {
                format!("you're the only admin of {name}: make another member an admin first, or delete it")
            });
        }
    }
    Ok((why, sole))
}

/// [`blockers`]' reasons alone, for the account page.
///
/// # Errors
/// On a database error.
pub async fn why_not(user_id: i64) -> laravel::Result<Vec<String>> {
    db::transaction(async |tx| blockers(tx, user_id).await.map(|(why, _)| why)).await
}

#[laravel::input]
#[validate(authenticated)]
pub struct DeleteInput {
    /// The account's email address, typed again.
    #[validate(required)]
    confirm: String,
}

/// `DELETE /api/ui/me`: delete the signed-in person's account and sign them out. 422 with what to do first when
/// something's in the way.
pub async fn delete(
    Authenticated(user): Authenticated<User>,
    auth: Auth<User>,
    hosts: laravel::config::Section<crate::config::HostUrls>,
    session: laravel::session::Session,
    Valid(p): Valid<DeleteInput>,
) -> laravel::Result<laravel::http::Response> {
    if !p.confirm.trim().eq_ignore_ascii_case(&user.email) {
        return Err(laravel::abort_with(422, "type your email address to confirm"));
    }
    super::recent::require(&session)?;
    let (user_id, pid, days) = (user.id, user.pid, PURGE_DAYS);
    // The organizations that would go with it: their open Checkouts first, as for any organization's delete
    let alone: Vec<i64> = db::query!(
        "SELECT m.organization_id FROM memberships m WHERE m.user_id = {user_id} AND NOT EXISTS \
           (SELECT 1 FROM memberships x WHERE x.organization_id = m.organization_id AND x.user_id <> {user_id})"
    )
    .select_as()
    .await?;
    for org_id in alone {
        super::org_delete::close_checkouts(org_id).await?;
    }
    let outcome = db::transaction(async |tx| {
        let (why, sole) = blockers(tx, user_id).await?;
        if !why.is_empty() {
            return Ok(Err(why));
        }
        for org_id in &sole {
            db::query!(tx, "DELETE FROM organizations WHERE id = {org_id}").delete().await?;
        }
        db::query!(tx, "DELETE FROM memberships WHERE user_id = {user_id}").delete().await?;
        db::query!(tx, "DELETE FROM identities WHERE user_id = {user_id}").delete().await?;
        db::query!(tx, "DELETE FROM user_tokens WHERE user_id = {user_id}").delete().await?;
        // A CLI sign-in approved before the delete would otherwise still collect a token (sc-10846)
        db::query!(tx, "DELETE FROM device_logins WHERE user_id = {user_id}").delete().await?;
        db::query!(tx, "DELETE FROM sessions WHERE user_id = {pid}").delete().await?;
        db::query!(tx, "DELETE FROM invitations WHERE for_user_id = {user_id} AND accepted_at IS NULL")
            .delete()
            .await?;
        let purge_on: String = db::query!(
            tx,
            "UPDATE users SET pid = gen_random_uuid(), name = 'Deleted account', \
               email = 'deleted-' || id || '@deleted.invalid', email_verified_at = NULL, avatar_url = NULL, \
               staff = false, personal_organization_id = NULL, heard_about_pending = false, \
               heard_about_source = NULL, heard_about_detail = NULL, deleted_at = now(), \
               purge_at = now() + make_interval(days => {days}), updated_at = now() \
             WHERE id = {user_id} RETURNING to_char(purge_at AT TIME ZONE 'UTC', 'FMDD FMMonth YYYY')"
        )
        .scalar()
        .await?
        .unwrap_or_default();
        let arguments = json!({ "user": pid, "organizations": sole }).to_string();
        db::query!(
            tx,
            "INSERT INTO admin_audit (user_id, client, tool, arguments, ok) \
             VALUES ({user_id}, 'web', 'account.delete', {arguments}::jsonb, true)"
        )
        .insert()
        .await?;
        Ok(Ok(purge_on))
    })
    .await?;
    let purge_on = outcome.map_err(|why| laravel::abort_with(422, format!("Not yet: {}.", why.join("; "))))?;
    tracing::info!(user_id, "deleted an account");
    let kind = Kind::AccountDeleted { purge_on };
    notify::queue(&kind, To::Address(user.email.clone()), None, &format!("account_deleted:{user_id}")).await?;
    auth.logout().await?;
    let body: Value = json!({ "ok": true });
    Ok(laravel::http::Response::new(Json(body)).with_cookie(super::sign_in::signed_in_hint(&hosts, false)))
}
