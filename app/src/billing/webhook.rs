//! Stripe's webhook (`POST /webhooks/stripe`), ported from today's server. Every event is safe to receive twice.
//!
//! - `checkout.session.completed`: the organization's subscription starts, on the plan it chose.
//! - `customer.subscription.created` and `.updated`: the plan (from its price's lookup key, so a change made in the
//!   portal shows), status, renewal date and whether it renews. Past due or unpaid shows a billing problem; paid up
//!   clears it.
//! - `customer.subscription.deleted`: no plan; the organization is back to its trial if any is left, else lapsed.
//! - `invoice.paid`: any payment problem is over. `invoice.payment_failed`: shows the problem.
//!
//! Subscription events apply only to the organization's own subscription, and only when newer than the last one
//! applied: Stripe sends events in any order and retries them for days. From VisualCI (Apache-2.0, changed: hosted
//! plans; no credit packs or automatic reloads).

use hmac::{Hmac, Mac};
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};
use sha2::Sha256;

use super::plan_by_id;
use super::stripe::plan_for_lookup_key;
use crate::config::Stripe;
use crate::notify::{self, Kind, To};

/// `POST /webhooks/stripe`.
pub async fn handle(
    stripe: laravel::config::Section<Stripe>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> laravel::Result<Json<Value>> {
    let Some(secret) = stripe.webhook_secret.as_deref().filter(|s| !s.is_empty()) else {
        return Err(laravel::abort(404));
    };
    let signature = headers.get("stripe-signature").and_then(|v| v.to_str().ok()).unwrap_or_default();
    if !verify_signature(secret, signature, &body, laravel::now().timestamp().as_second()) {
        return Err(laravel::abort_with(401, "bad signature"));
    }
    let event: Value = serde_json::from_slice(&body).map_err(|e| laravel::abort_with(400, e.to_string()))?;
    // A test-mode event never changes a live account's plans, nor a live event a test one's.
    if let Some(live) = stripe.live()
        && event["livemode"].as_bool() != Some(live)
    {
        return Err(laravel::abort_with(400, "the event's livemode doesn't match the Stripe key"));
    }
    let object = &event["data"]["object"];
    let text = |v: &Value| v.as_str().map(str::to_string);
    let kind = event["type"].as_str().unwrap_or_default();
    let Some(org_id) = org_for(object).await? else {
        return Ok(Json(json!({ "ignored": "not a Fleetlayer organization's" })));
    };
    let created = event["created"].as_i64().unwrap_or_default();
    match kind {
        "checkout.session.completed" if object["mode"] == "subscription" => {
            let subscription = text(&object["subscription"]);
            match which_subscription(org_id, subscription.as_deref()).await? {
                // A second checkout finished while the first is active (two tabs): keep the first, and say so
                Which::Other => {
                    record_payment_problem(org_id, TWO_SUBSCRIPTIONS).await?;
                }
                Which::Current => {
                    let plan = object["metadata"]["plan"].as_str().and_then(plan_by_id).map(|p| p.id);
                    let change = Change::Subscription(State {
                        plan,
                        status: None,
                        cancel_at_period_end: None,
                        period_end: None,
                        customer: text(&object["customer"]),
                        subscription,
                    });
                    subscription_event(org_id, created, change).await?;
                }
            }
        }
        "customer.subscription.created" | "customer.subscription.updated" | "customer.subscription.deleted"
            if matches!(which_subscription(org_id, object["id"].as_str()).await?, Which::Other) =>
        {
            return Ok(Json(json!({ "ignored": "another subscription" })));
        }
        "customer.subscription.created" | "customer.subscription.updated" => {
            let item = &object["items"]["data"][0];
            let plan = item["price"]["lookup_key"]
                .as_str()
                .and_then(plan_for_lookup_key)
                .or_else(|| object["metadata"]["plan"].as_str().and_then(plan_by_id))
                .map(|p| p.id);
            let change = Change::Subscription(State {
                plan,
                status: text(&object["status"]),
                cancel_at_period_end: Some(
                    object["cancel_at_period_end"].as_bool().unwrap_or(false) || object["cancel_at"].is_i64(),
                ),
                period_end: object["current_period_end"].as_i64().or_else(|| item["current_period_end"].as_i64()),
                customer: text(&object["customer"]),
                subscription: text(&object["id"]),
            });
            if !subscription_event(org_id, created, change).await? {
                return Ok(Json(json!({ "ignored": "an older event" })));
            }
        }
        "customer.subscription.deleted" => {
            if !subscription_event(org_id, created, Change::Ended).await? {
                return Ok(Json(json!({ "ignored": "an older event" })));
            }
        }
        "invoice.paid" => {
            // A paid invoice settles a payment problem, not a second subscription.
            db::query!(
                "UPDATE organizations SET billing_problem = NULL, updated_at = now() \
                 WHERE id = {org_id} AND billing_problem IS DISTINCT FROM {TWO_SUBSCRIPTIONS}"
            )
            .update()
            .await?;
        }
        "invoice.payment_failed" => {
            let number = object["number"].as_str().unwrap_or("an invoice");
            // Stripe emails the failed payment itself.
            record_payment_problem(org_id, &format!("Payment for {number} failed. Update the card in Manage billing."))
                .await?;
        }
        _ => return Ok(Json(json!({ "ignored": true }))),
    }
    Ok(Json(json!({ "ok": true })))
}

/// The organization a Stripe object belongs to: its `metadata[organization_id]`, else its customer's organization.
async fn org_for(object: &Value) -> laravel::Result<Option<i64>> {
    if let Some(id) = object["metadata"]["organization_id"].as_str().and_then(|s| s.parse::<i64>().ok()) {
        let exists: Option<i64> = db::query!("SELECT id FROM organizations WHERE id = {id}").scalar().await?;
        return Ok(exists);
    }
    let customer = object["customer"].as_str().or_else(|| object["customer"]["id"].as_str());
    let Some(customer) = customer else { return Ok(None) };
    db::query!("SELECT id FROM organizations WHERE stripe_customer_id = {customer}").scalar().await
}

const TWO_SUBSCRIPTIONS: &str = "This organization has two subscriptions. Cancel one in Manage billing.";
const PAYMENT_FAILED: &str = "The subscription's last payment failed. Update the card in Manage billing.";

/// A subscription's state as an event reports it; `None` leaves a field as it was.
struct State {
    plan: Option<&'static str>,
    status: Option<String>,
    cancel_at_period_end: Option<bool>,
    /// Unix seconds.
    period_end: Option<i64>,
    customer: Option<String>,
    subscription: Option<String>,
}

/// What a subscription event does.
enum Change {
    Subscription(State),
    /// The subscription ended: no plan.
    Ended,
}

/// Apply a subscription event created at `created` (Unix seconds) when it's newer than the last one applied: an older
/// one would undo a newer state (a late "active" after a cancellation). The check and the change happen in one
/// transaction with the organization's row locked, so two deliveries handled at once can't interleave. `false` when
/// it was older. A plan change emails the billing contact afterwards.
async fn subscription_event(org_id: i64, created: i64, change: Change) -> laravel::Result<bool> {
    let changed = db::transaction(async |tx| {
        let Some(row) = db::query!(
            tx,
            "SELECT plan, (stripe_event_at IS NULL OR stripe_event_at <= to_timestamp({created})) AS fresh \
             FROM organizations WHERE id = {org_id} FOR UPDATE"
        )
        .select_one()
        .await?
        else {
            return Ok(None);
        };
        if !row.try_get::<bool>("fresh")? {
            return Ok(None);
        }
        let before: String = row.try_get("plan")?;
        db::query!(tx, "UPDATE organizations SET stripe_event_at = to_timestamp({created}) WHERE id = {org_id}")
            .update()
            .await?;
        let after = match &change {
            Change::Subscription(s) => {
                let (plan, status, cancel, period_end) =
                    (s.plan, s.status.as_deref(), s.cancel_at_period_end, s.period_end);
                let (customer, subscription) = (s.customer.as_deref(), s.subscription.as_deref());
                let problem = matches!(status, Some("past_due" | "unpaid"));
                let settled = matches!(status, Some("active" | "trialing"));
                db::query!(
                    tx,
                    "UPDATE organizations SET plan = COALESCE({plan}, plan), \
                       subscription_status = COALESCE({status}, subscription_status, 'active'), \
                       cancel_at_period_end = COALESCE({cancel}, cancel_at_period_end), \
                       current_period_end = COALESCE(to_timestamp({period_end}::bigint), current_period_end), \
                       stripe_customer_id = COALESCE({customer}, stripe_customer_id), \
                       stripe_subscription_id = COALESCE({subscription}, stripe_subscription_id), \
                       billing_problem = CASE WHEN {problem} THEN {PAYMENT_FAILED} \
                         WHEN {settled} AND billing_problem = {PAYMENT_FAILED} THEN NULL ELSE billing_problem END, \
                       updated_at = now() WHERE id = {org_id}"
                )
                .update()
                .await?;
                plan.map_or_else(|| before.clone(), str::to_string)
            }
            Change::Ended => {
                db::query!(
                    tx,
                    "UPDATE organizations SET plan = CASE WHEN plan = 'staff' THEN plan ELSE 'none' END, \
                       subscription_status = 'canceled', stripe_subscription_id = NULL, \
                       cancel_at_period_end = false, current_period_end = NULL, updated_at = now() \
                     WHERE id = {org_id}"
                )
                .update()
                .await?;
                if before == super::STAFF.id { before.clone() } else { "none".to_string() }
            }
        };
        Ok(Some((before, after)))
    })
    .await?;
    let Some((before, after)) = changed else { return Ok(false) };
    if before != after {
        tracing::info!(org_id, from = before, to = after, "plan changed");
        let name = |id: &str| plan_by_id(id).map_or("No plan", |p| p.name).to_string();
        let kind = Kind::PlanChanged { from: name(&before), to: name(&after) };
        notify::queue(&kind, To::Billing(org_id), None, &format!("plan_changed:{org_id}:{after}:{created}")).await?;
    }
    Ok(true)
}

/// What an event about subscription `id` may do: `Current` when it's the organization's subscription (or it has
/// none), `Other` when the organization pays through another one.
enum Which {
    Current,
    Other,
}

async fn which_subscription(org_id: i64, id: Option<&str>) -> laravel::Result<Which> {
    let current: Option<String> = db::query!("SELECT stripe_subscription_id FROM organizations WHERE id = {org_id}")
        .scalar::<Option<String>>()
        .await?
        .flatten();
    Ok(match current {
        Some(current) if Some(current.as_str()) != id => Which::Other,
        _ => Which::Current,
    })
}

/// Show a billing problem on the organization's pages.
///
/// # Errors
/// On a database error.
pub async fn record_payment_problem(org_id: i64, message: &str) -> laravel::Result<()> {
    db::query!("UPDATE organizations SET billing_problem = {message}, updated_at = now() WHERE id = {org_id}")
        .update()
        .await?;
    tracing::warn!(org_id, message, "billing problem");
    Ok(())
}

/// Stripe's `t=<ts>,v1=<hmac>` signature, within five minutes of `now`, compared in constant time.
#[must_use]
pub fn verify_signature(secret: &str, header: &str, payload: &[u8], now: i64) -> bool {
    let mut timestamp = None;
    let mut signatures = Vec::new();
    for part in header.split(',') {
        match part.split_once('=') {
            Some(("t", t)) => timestamp = t.parse::<i64>().ok(),
            Some(("v1", s)) => signatures.push(s.to_string()),
            _ => {}
        }
    }
    let Some(t) = timestamp else { return false };
    if (now - t).abs() > 300 {
        return false;
    }
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else { return false };
    mac.update(format!("{t}.").as_bytes());
    mac.update(payload);
    let expected = hex::encode(mac.finalize().into_bytes());
    signatures
        .iter()
        .any(|s| s.len() == expected.len() && s.bytes().zip(expected.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0)
}
