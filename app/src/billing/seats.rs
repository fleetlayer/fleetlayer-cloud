//! The plan's seats (sc-9579): a subscription bills for every person in its organization, read-only members too (not
//! DocSpring's staff, who join only to help), so the plan item's quantity follows the member count. Every way a
//! membership changes (an invitation accepted, a removal, someone leaving, an account deleted, staff adding someone)
//! changes only `memberships`; this job notices the difference, whatever made it, and changes the quantity in Stripe.
//!
//! Nothing is charged when the members change (sc-11453): the change is prorated onto the next monthly invoice
//! (`create_prorations`), someone added for the rest of the period, someone removed credited, so a month has one
//! charge. A subscription that won't renew has no next invoice, so there a change is invoiced at once
//! (`always_invoice`), and stopping renewal invoices what's pending ([`invoice_pending`]).
//!
//! `organizations.seats` is the quantity Stripe's last event reported while the item is on the plan's current price.
//! A subscription still on a legacy plan's price (Solo, Team, Company) has none, so this moves it onto the current
//! price as well. Runs every minute while the plan can be sold; the heartbeat (`FLEETLAYER_SEATS_HEARTBEAT_URL`) fails
//! when a change Stripe should have made didn't happen.

use laravel::db;
use laravel::schedule::{self, Schedule};
use serde_json::Value;

use super::stripe::{self, Method, catalog, current_plan_price, plan_for_lookup_key};
use super::{PLANS, people};
use crate::heartbeat;

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule
        .call(scheduled)
        .name("billing-seats")
        .every_minute()
        .without_overlapping_for(laravel::time::SignedDuration::from_secs(600))
        .on_one_runner();
}

/// The scheduled run: [`run`] while the plan can be sold, and its heartbeat either way.
///
/// # Errors
/// On a database error.
pub async fn scheduled() -> laravel::Result<()> {
    let config = laravel::config();
    let stripe = &config.section::<crate::config::Config>().stripe;
    let key = stripe.secret_key.as_deref().filter(|k| !k.is_empty() && stripe.can_sell());
    let outcome = match key {
        Some(key) => run(key).await,
        None => Ok(Vec::new()),
    };
    let health = match &outcome {
        Ok(failed) if failed.is_empty() => Ok(()),
        Ok(failed) => Err(format!("seats not changed in Stripe for organizations {}", failed.join(", "))),
        Err(e) => Err(e.to_string()),
    };
    if let Err(e) = &health {
        tracing::error!(error = %e, "billing seats");
    }
    heartbeat::push(heartbeat::Heartbeat::Seats, health).await;
    outcome.map(|_| ())
}

/// Bring every live subscription's quantity to its organization's member count. Returns the organizations (IDs)
/// whose change failed; each failure is logged.
///
/// # Errors
/// On a database error.
pub async fn run(key: &str) -> laravel::Result<Vec<String>> {
    let due = db::query!(
        "SELECT o.id FROM organizations o WHERE o.plan <> 'staff' AND o.stripe_subscription_id IS NOT NULL \
           AND o.subscription_status IN ('active', 'trialing', 'past_due') \
           AND o.seats IS DISTINCT FROM (SELECT count(*) FROM memberships m JOIN users u ON u.id = m.user_id \
             WHERE m.organization_id = o.id AND NOT u.staff)::int \
         ORDER BY o.id"
    )
    .select()
    .await?;
    let mut failed = Vec::new();
    for row in due {
        let org_id: i64 = row.try_get("id")?;
        if let Err(e) = sync(key, org_id).await {
            tracing::error!(org_id, error = %e, "seats not changed in Stripe");
            failed.push(org_id.to_string());
        }
    }
    Ok(failed)
}

/// The plan item on a subscription: its ID, quantity, and whether it's on the plan's current price.
fn plan_item(sub: &Value) -> Option<(String, i64, bool)> {
    sub["items"]["data"].as_array()?.iter().find_map(|i| {
        let key = i["price"]["lookup_key"].as_str()?;
        plan_for_lookup_key(key)?;
        Some((i["id"].as_str()?.to_string(), i["quantity"].as_i64().unwrap_or(1), current_plan_price(key)))
    })
}

/// Bring organization `org_id`'s subscription to its member count (at least one) on the plan's current price, and
/// record the quantity Stripe then has.
///
/// # Errors
/// When Stripe can't be reached or refuses, or on a database error.
pub async fn sync(key: &str, org_id: i64) -> laravel::Result<()> {
    let Some(row) =
        db::query!("SELECT stripe_subscription_id, cancel_at_period_end FROM organizations WHERE id = {org_id}")
            .select_one()
            .await?
    else {
        return Ok(());
    };
    let Some(sub_id) = row.try_get::<Option<String>>("stripe_subscription_id")? else { return Ok(()) };
    let ending: bool = row.try_get("cancel_at_period_end")?;
    let wanted = people(org_id).await?.max(1);
    let sub = stripe::get(key, &format!("subscriptions/{sub_id}"), &[]).await?;
    let (item_id, quantity, current) =
        plan_item(&sub).ok_or_else(|| laravel::Error::msg(format!("subscription {sub_id} has no plan item")))?;
    let seats = if current && quantity == wanted {
        quantity
    } else {
        let price = catalog(key).await?.price(PLANS[0].id).ok_or_else(|| laravel::Error::msg("no price"))?.to_string();
        let form = [
            ("items[0][id]", item_id),
            ("items[0][price]", price),
            ("items[0][quantity]", wanted.to_string()),
            ("proration_behavior", if ending { "always_invoice" } else { "create_prorations" }.to_string()),
        ];
        let updated = stripe::request(key, Method::Post, &format!("subscriptions/{sub_id}"), &form, None).await?;
        tracing::info!(org_id, from = quantity, to = wanted, "seats changed");
        plan_item(&updated).filter(|i| i.2).map_or(wanted, |i| i.1)
    };
    let seats = i32::try_from(seats).unwrap_or(i32::MAX);
    db::query!("UPDATE organizations SET seats = {seats}, updated_at = now() WHERE id = {org_id}").update().await?;
    Ok(())
}

/// Before a subscription stops renewing: invoice the seat changes still waiting for the next invoice, which won't come.
///
/// # Errors
/// When Stripe can't be reached or refuses.
pub async fn invoice_pending(key: &str, customer: &str, sub_id: &str) -> laravel::Result<()> {
    let query = [("customer", customer.to_string()), ("pending", "true".to_string()), ("limit", "1".to_string())];
    let pending = stripe::get(key, "invoiceitems", &query).await?;
    if pending["data"].as_array().is_none_or(Vec::is_empty) {
        return Ok(());
    }
    let form = [
        ("customer", customer.to_string()),
        ("subscription", sub_id.to_string()),
        ("pending_invoice_items_behavior", "include".to_string()),
        ("auto_advance", "true".to_string()),
    ];
    stripe::post(key, "invoices", &form).await?;
    Ok(())
}
