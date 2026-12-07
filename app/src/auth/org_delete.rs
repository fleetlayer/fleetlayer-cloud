//! An admin deletes an organization (`DELETE /api/ui/orgs/{org}`), typing its slug to confirm, when nothing outside
//! the app depends on it: no hosted plane was ever sent to the provisioner (it holds the plane's name and data until
//! its own delete, sc-10772), and no subscription is live in Stripe. A person's own organization goes with their
//! account instead (sc-10770). The other members are told. Its Stripe customer, if any, stays in Stripe with its
//! invoices.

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

/// Why organization `org_id` can't be deleted, or `None` when it can. Locks its row, so a plane or a subscription
/// can't arrive between the check and the delete.
///
/// # Errors
/// On a database error.
pub async fn blocked(tx: &mut db::AnyTransaction<'_>, org_id: i64) -> laravel::Result<Option<&'static str>> {
    let row = db::query!(
        tx,
        "SELECT EXISTS (SELECT 1 FROM users WHERE personal_organization_id = o.id) AS personal, \
           EXISTS (SELECT 1 FROM planes WHERE organization_id = o.id AND sent_at IS NOT NULL) AS sent, \
           (o.stripe_subscription_id IS NOT NULL \
             AND COALESCE(o.subscription_status, '') NOT IN ('canceled', 'incomplete_expired')) AS subscribed \
         FROM organizations o WHERE o.id = {org_id} FOR UPDATE OF o"
    )
    .select_one()
    .await?;
    let Some(row) = row else { return Ok(Some("there's no such organization")) };
    Ok(if row.try_get::<bool>("personal")? {
        Some("it's someone's own organization, which goes with their account")
    } else if row.try_get::<bool>("subscribed")? {
        Some("it has a subscription: cancel it in Manage billing, and delete the organization once it has ended")
    } else if row.try_get::<bool>("sent")? {
        Some("it has had a hosted plane: write to support@fleetlayer.ai to delete it with the plane's data")
    } else {
        None
    })
}

/// [`blocked`] on its own, for the organization's page.
///
/// # Errors
/// On a database error.
pub async fn why_not(org_id: i64) -> laravel::Result<Option<&'static str>> {
    db::transaction(async |tx| blocked(tx, org_id).await).await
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
    Valid(p): Valid<DeleteInput>,
) -> laravel::Result<Json<Value>> {
    let (org_id, name, role) = super::invitations::org_role(&user, &slug).await?;
    if role != Role::Admin {
        return Err(laravel::abort_with(403, "only admins delete an organization"));
    }
    if p.confirm.trim() != slug {
        return Err(laravel::abort_with(422, "type the organization's slug to confirm"));
    }
    let user_id = user.id;
    let outcome = db::transaction(async |tx| {
        if let Some(why) = blocked(tx, org_id).await? {
            return Ok(Err(why));
        }
        let others: Vec<i64> = db::query!(
            tx,
            "SELECT user_id FROM memberships WHERE organization_id = {org_id} AND user_id <> {user_id} ORDER BY id"
        )
        .select_as()
        .await?;
        db::query!(tx, "DELETE FROM organizations WHERE id = {org_id}").delete().await?;
        Ok(Ok(others))
    })
    .await?;
    let others = outcome.map_err(|why| laravel::abort_with(422, format!("{name} can't be deleted: {why}")))?;
    tracing::info!(org_id, slug, by = user_id, "deleted an organization");
    // Told without the organization, whose outbox rows went with it
    let kind = Kind::OrgDeleted { org: name, by: user.name.clone() };
    for member in others {
        notify::queue(&kind, To::User(member), None, &format!("org_deleted:{org_id}:{member}")).await?;
    }
    Ok(Json(json!({ "ok": true })))
}
