//! Stripe's webhook (`POST /webhooks/stripe`), ported from today's server. Every event is safe to receive twice.
//!
//! - `customer.subscription.created` and `.updated`: the plan (from its price's lookup key, so a change made in the
//!   portal shows), its quantity (`seats`, while on the plan's current price), its discount (the beta's coupon, read
//!   from Stripe when the event names it only by ID), status, renewal date and whether it renews. Past due or unpaid shows a billing problem; paid up
//!   clears it. Only these events set a subscription's state.
//! - `checkout.session.completed`: records the subscription, its customer and the plan chosen, and nothing else: its
//!   status comes from the subscription's own events, which Stripe may send before or after it.
//! - `customer.subscription.deleted`: no plan; the organization is back to its trial if any is left, else lapsed. The
//!   ended subscription's ID stays, so a late event about it can't bring it back.
//! - `invoice.paid`: any payment problem is over. `invoice.payment_failed`: shows the problem.
//!
//! An organization pays through one subscription. Events about another one, while that one is live, are ignored and
//! show a notice; cancelling either clears it (and when the tracked one is cancelled, the other is adopted). The
//! check and the change happen with the organization's row locked, and a subscription event applies only when newer
//! than the last one applied: Stripe sends events in any order and retries them for days. From VisualCI
//! (Apache-2.0, changed: hosted plans; no credit packs or automatic reloads).

use hmac::{Hmac, KeyInit, Mac};
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};
use sha2::Sha256;

use super::stripe::{STORAGE_PRICE, current_plan_price, plan_for_lookup_key};
use super::{live_status, plan_by_id};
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
        // A subscription for an organization that was deleted: cancelled and refunded, never billed (sc-10828)
        if let Some(subscription) = super::orphans::orphaned(kind, object).await? {
            let key = stripe.secret_key.as_deref().filter(|k| !k.is_empty()).ok_or_else(|| laravel::abort(503))?;
            super::orphans::cancel(key, &subscription).await?;
            return Ok(Json(json!({ "cancelled": "its organization was deleted" })));
        }
        return Ok(Json(json!({ "ignored": "not a Fleetlayer organization's" })));
    };
    let created = event["created"].as_i64().unwrap_or_default();
    let outcome = match kind {
        "checkout.session.completed" if object["mode"] == "subscription" => {
            // Never Staff: Stripe sells only the plans (sc-10760)
            let plan = object["metadata"]["plan"]
                .as_str()
                .and_then(plan_by_id)
                .filter(|p| p.id != super::STAFF.id)
                .map(|p| p.id);
            let change = Change::Checkout { plan, customer: text(&object["customer"]) };
            subscription_event(org_id, created, object["subscription"].as_str(), change).await?
        }
        "customer.subscription.created" | "customer.subscription.updated" => {
            let expanded = with_discounts(&stripe, object).await?;
            let Some(state) = State::of(expanded.as_ref().unwrap_or(object)) else {
                return Ok(Json(json!({ "ignored": "not a Fleetlayer plan's subscription" })));
            };
            subscription_event(org_id, created, object["id"].as_str(), Change::Subscription(state)).await?
        }
        "customer.subscription.deleted" => {
            let outcome = subscription_event(org_id, created, object["id"].as_str(), Change::Ended).await?;
            if outcome == Outcome::EndedWithAnother {
                adopt_another(&stripe, org_id, created, object["customer"].as_str(), object["id"].as_str()).await?;
            }
            outcome
        }
        "invoice.paid" => {
            // A paid invoice settles a payment problem, not a second subscription.
            db::query!(
                "UPDATE organizations SET billing_problem = NULL, updated_at = now() \
                 WHERE id = {org_id} AND billing_problem IS DISTINCT FROM {TWO_SUBSCRIPTIONS}"
            )
            .update()
            .await?;
            Outcome::Applied
        }
        "invoice.payment_failed" => {
            let number = object["number"].as_str().unwrap_or("an invoice");
            // Stripe emails the failed payment itself.
            record_payment_problem(org_id, &format!("Payment for {number} failed. Update the card in Manage billing."))
                .await?;
            Outcome::Applied
        }
        _ => return Ok(Json(json!({ "ignored": true }))),
    };
    Ok(Json(match outcome {
        Outcome::Applied | Outcome::EndedWithAnother => json!({ "ok": true }),
        Outcome::Older => json!({ "ignored": "an older event" }),
        Outcome::Other => json!({ "ignored": "another subscription" }),
        Outcome::Ended => json!({ "ignored": "an ended subscription" }),
    }))
}

/// The organization a Stripe object belongs to: its `metadata[organization_id]` (when its customer, if any, is that
/// organization's or it has none yet), else its customer's organization.
async fn org_for(object: &Value) -> laravel::Result<Option<i64>> {
    let customer = object["customer"].as_str().or_else(|| object["customer"]["id"].as_str());
    if let Some(id) = object["metadata"]["organization_id"].as_str().and_then(|s| s.parse::<i64>().ok()) {
        // The metadata names the organization, and its customer must be the organization's once it has one (sc-10760)
        let found: Option<i64> = db::query!(
            "SELECT id FROM organizations WHERE id = {id} \
               AND ({customer}::text IS NULL OR stripe_customer_id IS NULL OR stripe_customer_id = {customer})"
        )
        .scalar()
        .await?;
        if found.is_none() {
            tracing::warn!(organization = id, customer, "a Stripe object's customer isn't its organization's: ignored");
        }
        return Ok(found);
    }
    let Some(customer) = customer else { return Ok(None) };
    db::query!("SELECT id FROM organizations WHERE stripe_customer_id = {customer}").scalar().await
}

const TWO_SUBSCRIPTIONS: &str = "This organization has two subscriptions. Cancel one in Manage billing.";
const PAYMENT_FAILED: &str = "The subscription's last payment failed. Update the card in Manage billing.";

/// A subscription's state, from a Stripe subscription object.
struct State {
    plan: Option<&'static str>,
    status: Option<String>,
    cancel_at_period_end: bool,
    /// Unix seconds.
    period_end: Option<i64>,
    customer: Option<String>,
    /// Storage add-ons: the storage item's quantity.
    storage_packs: i32,
    /// The plan item's quantity, while it's on the plan's current price (`billing::seats`).
    seats: Option<i32>,
    /// Its discount: percent off, and when it ends (Unix seconds).
    discount: Option<(f64, Option<i64>)>,
}

/// A subscription's discount: percent off and its end. Stripe gives it as `discount` (older API versions) or as
/// expanded `discounts`; a coupon named only by ID is known when it's the beta's.
fn discount_of(object: &Value) -> Option<(f64, Option<i64>)> {
    let d = if object["discount"].is_object() {
        &object["discount"]
    } else {
        object["discounts"].as_array()?.iter().find(|d| d.is_object())?
    };
    let coupon = if d["coupon"].is_null() { &d["source"]["coupon"] } else { &d["coupon"] };
    let beta = super::BETA_COUPON;
    let percent =
        coupon["percent_off"].as_f64().or_else(|| (coupon.as_str() == Some(beta.id)).then_some(beta.percent_off))?;
    Some((percent, d["end"].as_i64()))
}

/// The subscription with its discounts expanded, when the event names them only by ID (newer API versions) and
/// there's a key to ask Stripe with. Only `discounts` is taken from Stripe's answer: the rest is the event's.
async fn with_discounts(stripe: &Stripe, object: &Value) -> laravel::Result<Option<Value>> {
    let ids = object["discounts"].as_array().is_some_and(|d| !d.is_empty() && d.iter().all(Value::is_string));
    let key = stripe.secret_key.as_deref().filter(|k| !k.is_empty());
    let (true, Some(key), Some(id)) = (ids, key, object["id"].as_str()) else { return Ok(None) };
    let fetched =
        super::stripe::get(key, &format!("subscriptions/{id}"), &[("expand[]", "discounts".to_string())]).await?;
    let mut object = object.clone();
    object["discounts"] = fetched["discounts"].clone();
    Ok(Some(object))
}

impl State {
    /// `None` for a subscription with no Fleetlayer plan's price (`fleetlayer_<plan>_monthly`): not ours (sc-10760).
    fn of(object: &Value) -> Option<Self> {
        let items = object["items"]["data"].as_array().map(Vec::as_slice).unwrap_or_default();
        let lookup = |i: &Value| i["price"]["lookup_key"].as_str().map(str::to_string);
        let (item, plan) =
            items.iter().find_map(|i| lookup(i).as_deref().and_then(plan_for_lookup_key).map(|p| (i, p.id)))?;
        let storage_packs = items
            .iter()
            .find(|i| lookup(i).as_deref() == Some(STORAGE_PRICE))
            .and_then(|i| i["quantity"].as_i64())
            .and_then(|q| i32::try_from(q).ok())
            .unwrap_or(0);
        let current = lookup(item).as_deref().is_some_and(current_plan_price);
        let seats = item["quantity"].as_i64().and_then(|q| i32::try_from(q).ok()).filter(|_| current);
        Some(Self {
            storage_packs,
            seats,
            discount: discount_of(object),
            plan: Some(plan),
            status: object["status"].as_str().map(str::to_string),
            cancel_at_period_end: object["cancel_at_period_end"].as_bool().unwrap_or(false)
                || object["cancel_at"].is_i64(),
            period_end: object["current_period_end"].as_i64().or_else(|| item["current_period_end"].as_i64()),
            customer: object["customer"].as_str().map(str::to_string),
        })
    }
}

/// What an event does to the organization's subscription.
enum Change {
    /// Checkout finished: the subscription, its customer and the plan chosen.
    Checkout {
        plan: Option<&'static str>,
        customer: Option<String>,
    },
    Subscription(State),
    /// The subscription ended: no plan.
    Ended,
}

/// What became of an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Applied,
    /// Older than the last subscription event applied.
    Older,
    /// About a subscription other than the organization's live one.
    Other,
    /// About a subscription that has ended.
    Ended,
    /// The organization's subscription ended while it had a second one: adopt that.
    EndedWithAnother,
}

/// Apply an event about subscription `sub` created at `created` (Unix seconds). With the organization's row locked:
/// an event about another subscription while the organization's own is live changes nothing but the notice; one about
/// an ended subscription changes nothing; a subscription event older than the last one applied changes nothing (a
/// late "active" would undo a cancellation). Checkout's event isn't ordered against the subscription's own events,
/// so it neither checks nor moves that clock, and it never sets a status. Afterwards the billing contact is emailed: a
/// plan change on a live subscription, the subscription's end, and (once per subscription) Stripe giving up on its
/// payment (`unpaid`).
async fn subscription_event(org_id: i64, created: i64, sub: Option<&str>, change: Change) -> laravel::Result<Outcome> {
    let done = db::transaction(async |tx| {
        let Some(row) = db::query!(
            tx,
            "SELECT plan, stripe_subscription_id, subscription_status, billing_problem, \
               (stripe_event_at IS NULL OR stripe_event_at <= to_timestamp({created})) AS fresh \
             FROM organizations WHERE id = {org_id} FOR UPDATE"
        )
        .select_one()
        .await?
        else {
            return Ok((Outcome::Older, None));
        };
        let current: Option<String> = row.try_get("stripe_subscription_id")?;
        let status: Option<String> = row.try_get("subscription_status")?;
        let before: String = row.try_get("plan")?;
        let two = row.try_get::<Option<String>>("billing_problem")?.as_deref() == Some(TWO_SUBSCRIPTIONS);
        let same = current.is_some() && current.as_deref() == sub;
        if !same && current.is_some() && live_status(status.as_deref()) {
            // Another subscription while ours is live: a live one is a second charge to sort out; an ended one, sorted
            let other_live = match &change {
                Change::Checkout { .. } => true,
                Change::Subscription(s) => live_status(s.status.as_deref()),
                Change::Ended => false,
            };
            let notice = if other_live { Some(TWO_SUBSCRIPTIONS) } else if two { None } else { return Ok((Outcome::Other, None)) };
            db::query!(tx, "UPDATE organizations SET billing_problem = {notice}, updated_at = now() WHERE id = {org_id}")
                .update()
                .await?;
            return Ok((Outcome::Other, None));
        }
        if same && status.as_deref() == Some("canceled") {
            return Ok((Outcome::Ended, None));
        }
        let ordered = !matches!(change, Change::Checkout { .. });
        if ordered && !row.try_get::<bool>("fresh")? {
            return Ok((Outcome::Older, None));
        }
        if ordered {
            db::query!(tx, "UPDATE organizations SET stripe_event_at = to_timestamp({created}) WHERE id = {org_id}")
                .update()
                .await?;
        }
        // A new subscription in place of an ended one starts from nothing.
        let fresh_sub = !same;
        let mut newly_unpaid = false;
        let (after, live) = match &change {
            Change::Checkout { plan, customer } => {
                let (plan, customer) = (*plan, customer.as_deref());
                db::query!(
                    tx,
                    "UPDATE organizations SET plan = COALESCE({plan}, plan), \
                       stripe_customer_id = COALESCE({customer}, stripe_customer_id), \
                       stripe_subscription_id = COALESCE({sub}, stripe_subscription_id), \
                       subscription_status = CASE WHEN {fresh_sub} THEN NULL ELSE subscription_status END, \
                       cancel_at_period_end = CASE WHEN {fresh_sub} THEN false ELSE cancel_at_period_end END, \
                       current_period_end = CASE WHEN {fresh_sub} THEN NULL ELSE current_period_end END, \
                       updated_at = now() WHERE id = {org_id}"
                )
                .update()
                .await?;
                let live = !fresh_sub && live_status(status.as_deref());
                (plan.map_or_else(|| before.clone(), str::to_string), live)
            }
            Change::Subscription(s) => {
                let (plan, new_status, cancel, period_end) =
                    (s.plan, s.status.as_deref(), s.cancel_at_period_end, s.period_end);
                let (customer, packs, seats) = (s.customer.as_deref(), s.storage_packs, s.seats);
                let (discount, discount_end) = (s.discount.map(|d| d.0), s.discount.and_then(|d| d.1));
                let problem = matches!(new_status, Some("past_due" | "unpaid"));
                let settled = matches!(new_status, Some("active" | "trialing"));
                db::query!(
                    tx,
                    "UPDATE organizations SET plan = COALESCE({plan}, plan), \
                       subscription_status = {new_status}, cancel_at_period_end = {cancel}, \
                       current_period_end = to_timestamp({period_end}::bigint), storage_packs = {packs}, seats = {seats}, \
                       discount_percent = {discount}, discount_ends_at = to_timestamp({discount_end}::bigint), \
                       stripe_customer_id = COALESCE({customer}, stripe_customer_id), \
                       stripe_subscription_id = COALESCE({sub}, stripe_subscription_id), \
                       billing_problem = CASE WHEN {problem} THEN {PAYMENT_FAILED} \
                         WHEN {settled} AND billing_problem = {PAYMENT_FAILED} THEN NULL ELSE billing_problem END, \
                       payment_failing_since = CASE WHEN {problem} THEN COALESCE(payment_failing_since, now()) END, \
                       updated_at = now() WHERE id = {org_id}"
                )
                .update()
                .await?;
                newly_unpaid = new_status == Some("unpaid") && (fresh_sub || status.as_deref() != Some("unpaid"));
                (plan.map_or_else(|| before.clone(), str::to_string), live_status(new_status))
            }
            Change::Ended => {
                db::query!(
                    tx,
                    "UPDATE organizations SET plan = CASE WHEN plan = 'staff' THEN plan ELSE 'none' END, \
                       subscription_status = 'canceled', stripe_subscription_id = COALESCE({sub}, stripe_subscription_id), \
                       cancel_at_period_end = false, current_period_end = NULL, storage_packs = 0, seats = NULL, \
                       discount_percent = NULL, discount_ends_at = NULL, \
                       payment_failing_since = NULL, \
                       billing_problem = CASE WHEN billing_problem IN ({TWO_SUBSCRIPTIONS}, {PAYMENT_FAILED}) THEN NULL \
                         ELSE billing_problem END, \
                       updated_at = now() WHERE id = {org_id}"
                )
                .update()
                .await?;
                let after = if before == super::STAFF.id { before.clone() } else { "none".to_string() };
                if two {
                    return Ok((Outcome::EndedWithAnother, Some((before, after, false, false))));
                }
                (after, false)
            }
        };
        Ok((Outcome::Applied, Some((before, after, live, newly_unpaid))))
    })
    .await?;
    let (outcome, changed) = done;
    // Stripe gave up retrying this subscription's payment, with this event
    let stopped = changed.as_ref().filter(|c| c.3).and(sub);
    if let Some((before, after, live, _)) = changed
        && before != after
        && (live || after == "none")
    {
        tracing::info!(org_id, from = before, to = after, "plan changed");
        if after == "none" {
            // No plan any more: a billing problem, not a receipt, so nobody's preference turns it off
            notify::queue(
                &Kind::SubscriptionEnded,
                To::Billing(org_id),
                None,
                &format!("subscription_ended:{org_id}:{created}"),
            )
            .await?;
        } else {
            let name = |id: &str| plan_by_id(id).map_or("No plan", |p| p.name).to_string();
            let kind = Kind::PlanChanged { from: name(&before), to: name(&after) };
            notify::queue(&kind, To::Billing(org_id), None, &format!("plan_changed:{org_id}:{after}:{created}"))
                .await?;
        }
    }
    if let Some(sub) = stopped {
        // Stripe gave up retrying: once per subscription
        notify::queue(&Kind::PaymentStopped, To::Billing(org_id), None, &format!("payment_stopped:{org_id}:{sub}"))
            .await?;
    }
    Ok(outcome)
}

/// The organization's subscription ended while it had a second, live one: find that in Stripe and pay through it.
async fn adopt_another(
    stripe: &Stripe,
    org_id: i64,
    created: i64,
    customer: Option<&str>,
    ended: Option<&str>,
) -> laravel::Result<()> {
    let (Some(key), Some(customer)) = (stripe.secret_key.as_deref().filter(|k| !k.is_empty()), customer) else {
        return Ok(());
    };
    let list = super::stripe::get(
        key,
        "subscriptions",
        &[("customer", customer.to_string()), ("status", "all".into()), ("limit", "20".into())],
    )
    .await?;
    let other = list["data"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| s["id"].as_str().is_some() && s["id"].as_str() != ended && live_status(s["status"].as_str()));
    if let Some(sub) = other {
        // Its state as of now: newer than the deletion that prompted it.
        if let Some(state) = State::of(sub) {
            subscription_event(org_id, created, sub["id"].as_str(), Change::Subscription(state)).await?;
            tracing::info!(org_id, subscription = sub["id"].as_str(), "adopted the other subscription");
        }
    }
    Ok(())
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
