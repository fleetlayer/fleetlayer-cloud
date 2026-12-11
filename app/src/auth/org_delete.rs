//! An admin deletes an organization (`DELETE /api/ui/orgs/{org}`), typing its slug to confirm, when nothing outside
//! the app depends on it: no hosted plane was ever sent to the provisioner (it holds the plane's name and data until
//! its own delete, sc-10772). A person's own organization goes with their account instead (sc-10770). Its customer's
//! open Checkout sessions are expired first, so none completes once it's gone (`crate::billing::orphans`, sc-10828).
//! A live subscription ends at once, with no refund for the rest of the period
//! ([`crate::billing::orphans::end_with_org`]), and whoever gets its billing emails gets a receipt of that. The other
//! members are told, and `admin_audit` keeps a row of who deleted what, for support. Its Stripe customer, if any,
//! stays in Stripe with its invoices.

use laravel::auth::Authenticated;
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use super::Role;
use crate::models::User;
use crate::notify::{self, Kind, To};

pub fn routes(route: &mut Router) {
    route.delete("/api/ui/orgs/{org}", delete);
}

/// Why organization `org_id` can't be deleted by `by`, or `None` when it can. Locks its row, so a plane or a
/// subscription can't arrive between the check and the delete.
///
/// # Errors
/// On a database error.
pub async fn blocked(tx: &mut db::AnyTransaction<'_>, org_id: i64, by: i64) -> laravel::Result<Option<String>> {
    blocked_for(tx, org_id, false, by).await
}

/// [`blocked`], or with `with_account` for a person deleting their account, whose own organization goes with it.
/// A live subscription ends with the organization, so only its billing owner (as `billing_owner::of` reads it) may
/// delete one that has it, and not with their account.
///
/// # Errors
/// On a database error.
pub async fn blocked_for(
    tx: &mut db::AnyTransaction<'_>,
    org_id: i64,
    with_account: bool,
    by: i64,
) -> laravel::Result<Option<String>> {
    let row = db::query!(
        tx,
        "SELECT EXISTS (SELECT 1 FROM users WHERE personal_organization_id = o.id) AS personal, \
           EXISTS (SELECT 1 FROM planes WHERE organization_id = o.id AND sent_at IS NOT NULL) AS sent, \
           (o.stripe_subscription_id IS NOT NULL \
             AND COALESCE(o.subscription_status, '') NOT IN ('canceled', 'incomplete_expired')) AS subscribed, \
           (SELECT u.id FROM users u WHERE u.id = COALESCE((SELECT bm.user_id FROM memberships bm \
              WHERE bm.organization_id = o.id AND bm.user_id = o.billing_owner_id), (SELECT am.user_id \
              FROM memberships am WHERE am.organization_id = o.id AND am.role = 'admin' ORDER BY am.id LIMIT 1))) \
             AS owner, \
           (SELECT u.name FROM users u WHERE u.id = COALESCE((SELECT bm.user_id FROM memberships bm \
              WHERE bm.organization_id = o.id AND bm.user_id = o.billing_owner_id), (SELECT am.user_id \
              FROM memberships am WHERE am.organization_id = o.id AND am.role = 'admin' ORDER BY am.id LIMIT 1))) \
             AS owner_name \
         FROM organizations o WHERE o.id = {org_id} FOR UPDATE OF o"
    )
    .select_one()
    .await?;
    let Some(row) = row else { return Ok(Some("there's no such organization".into())) };
    let subscribed = row.try_get::<bool>("subscribed")?;
    Ok(if row.try_get::<bool>("personal")? && !with_account {
        Some("it's someone's own organization, which goes with their account".into())
    } else if subscribed && with_account && row.try_get::<bool>("personal")? {
        // Their own organization can't be deleted on its page (it goes with the account), so the way out is to let
        // the subscription end
        Some(
            "its subscription is still running. Stop its renewal on its billing page, then delete your account once \
             the subscription has ended"
                .into(),
        )
    } else if subscribed && with_account {
        Some("it has a subscription: delete it on its own page first".into())
    } else if subscribed && row.try_get::<Option<i64>>("owner")? != Some(by) {
        let owner = row.try_get::<Option<String>>("owner_name")?.unwrap_or_else(|| "its billing owner".into());
        Some(format!("it has a subscription, which ends with it, so only its billing owner ({owner}) can delete it"))
    } else if row.try_get::<bool>("sent")? {
        Some("it has had a hosted plane: write to support@fleetlayer.ai to delete it with the plane's data".into())
    } else {
        None
    })
}

/// [`blocked`] on its own, for the organization's page.
///
/// # Errors
/// On a database error.
pub async fn why_not(org_id: i64, by: i64) -> laravel::Result<Option<String>> {
    db::transaction(async |tx| blocked(tx, org_id, by).await).await
}

/// Expires organization `org_id`'s open Checkout sessions before it's deleted: nothing paid for before the delete may
/// finish after it, so a Stripe that can't be asked keeps the organization (503).
///
/// # Errors
/// 503 when Stripe can't be asked; a database error.
pub async fn close_checkouts(org_id: i64) -> laravel::Result<()> {
    let customer: Option<String> =
        db::query!("SELECT stripe_customer_id FROM organizations WHERE id = {org_id}").scalar().await?.flatten();
    if let Some(customer) = customer {
        let key = laravel::config().section::<crate::config::Stripe>().secret_key.clone().filter(|k| !k.is_empty());
        let key = key.ok_or_else(|| laravel::abort_with(503, "billing isn't available: try again later"))?;
        crate::billing::orphans::expire_open_checkouts(&key, &customer).await.map_err(|e| {
            tracing::error!(error = %e, org_id, "expiring Checkout sessions before a delete");
            laravel::abort_with(503, "billing isn't available: try again later")
        })?;
    }
    Ok(())
}

#[laravel::input]
#[validate(authenticated)]
pub struct DeleteInput {
    /// The organization's slug, typed again.
    #[validate(required)]
    confirm: String,
}

/// `DELETE /api/ui/orgs/{org}` (admins): delete the organization, its memberships, invitations and planes that were
/// never sent. 422 with the reason when it can't go.
pub async fn delete(
    Authenticated(user): Authenticated<User>,
    Params(slug): Params<String>,
    session: laravel::session::Session,
    Valid(p): Valid<DeleteInput>,
) -> laravel::Result<Json<Value>> {
    let (org_id, name, role) = super::invitations::org_role(&user, &slug).await?;
    if role != Role::Admin {
        return Err(laravel::abort_with(403, "only admins delete an organization"));
    }
    if p.confirm.trim() != slug {
        return Err(laravel::abort_with(422, "type the organization's slug to confirm"));
    }
    super::recent::require(&session)?;
    close_checkouts(org_id).await?;
    if let Some(why) = why_not(org_id, user.id).await? {
        return Err(laravel::abort_with(422, format!("{name} can't be deleted: {why}")));
    }
    let ended = end_subscription(org_id).await?;
    let user_id = user.id;
    let arguments = json!({ "organization": slug, "id": org_id, "name": name }).to_string();
    let outcome = db::transaction(async |tx| {
        if let Some(why) = blocked(tx, org_id, user_id).await? {
            return Ok(Err(why));
        }
        // Still an admin once the row is locked: a demotion that raced the request wins
        let admin: Option<String> = db::query!(
            tx,
            "SELECT role FROM memberships WHERE organization_id = {org_id} AND user_id = {user_id} FOR UPDATE"
        )
        .scalar()
        .await?;
        if admin.as_deref() != Some("admin") {
            return Ok(Err("you're no longer its admin".to_string()));
        }
        let others: Vec<i64> = db::query!(
            tx,
            "SELECT user_id FROM memberships WHERE organization_id = {org_id} AND user_id <> {user_id} ORDER BY id"
        )
        .select_as()
        .await?;
        db::query!(tx, "DELETE FROM organizations WHERE id = {org_id}").delete().await?;
        db::query!(
            tx,
            "INSERT INTO admin_audit (user_id, client, tool, arguments, ok) \
             VALUES ({user_id}, 'web', 'orgs.delete', {arguments}::jsonb, true)"
        )
        .insert()
        .await?;
        Ok(Ok(others))
    })
    .await?;
    let others = outcome.map_err(|why| laravel::abort_with(422, format!("{name} can't be deleted: {why}")))?;
    tracing::info!(org_id, slug, by = user_id, "deleted an organization");
    // Told without the organization, whose outbox rows went with it
    let kind = Kind::OrgDeleted { org: name.clone(), by: user.name.clone() };
    for member in others {
        notify::queue(&kind, To::User(member), None, &format!("org_deleted:{org_id}:{member}")).await?;
    }
    if let Some((plan, to)) = ended {
        // Whoever gets the billing emails; the billing owner deleting it when nobody resolves
        let to = to.unwrap_or_else(|| user.email.clone());
        let ended_on = laravel::now().timestamp().strftime("%-d %B %Y").to_string();
        let kind = Kind::SubscriptionEndedWithOrg { org: name, plan, by: user.name.clone(), ended_on };
        notify::queue(&kind, To::Address(to), None, &format!("subscription_ended_with_org:{org_id}")).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

/// Organization `org_id`'s live subscription, ended for its delete: its plan's name, and the address its billing
/// emails go to (the billing email, else the billing owner's) if one resolves, for the receipt. None when it has no
/// live one.
///
/// # Errors
/// 503 when Stripe can't be asked or refuses; a database error.
async fn end_subscription(org_id: i64) -> laravel::Result<Option<(String, Option<String>)>> {
    let row = db::query!(
        "SELECT stripe_subscription_id AS sub, plan, NULLIF(trim(billing_email), '') AS billing FROM organizations \
         WHERE id = {org_id} AND stripe_subscription_id IS NOT NULL \
           AND COALESCE(subscription_status, '') NOT IN ('canceled', 'incomplete_expired')"
    )
    .select_one()
    .await?;
    let Some(row) = row else { return Ok(None) };
    let (sub, plan) = (row.try_get::<String>("sub")?, row.try_get::<String>("plan")?);
    let to = match row.try_get::<Option<String>>("billing")? {
        Some(billing) => Some(billing),
        None => match super::billing_owner::of(org_id).await? {
            Some(owner) => db::query!("SELECT email FROM users WHERE id = {owner}").scalar::<String>().await?,
            None => None,
        },
    };
    let key = laravel::config().section::<crate::config::Stripe>().secret_key.clone().filter(|k| !k.is_empty());
    let key = key.ok_or_else(|| laravel::abort_with(503, "billing isn't available: try again later"))?;
    crate::billing::orphans::end_with_org(&key, &sub).await.map_err(|e| {
        tracing::error!(error = %e, org_id, "ending a subscription before a delete");
        laravel::abort_with(503, "billing isn't available: try again later")
    })?;
    let plan = crate::billing::plan_by_id(&plan).map_or_else(|| plan.clone(), |p| p.name.to_string());
    Ok(Some((plan, to)))
}
