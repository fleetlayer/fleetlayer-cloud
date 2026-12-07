//! Stripe billing that outlives its organization (hosted audit's sc-10828). Deleting an organization
//! (`crate::auth::org_delete`) first expires its customer's open Checkout sessions, so nothing started before the
//! delete can finish after it. Anything that still arrives (a session expired too late, a race) is a subscription
//! for an organization that's gone: the webhook cancels it at once, refunds its first payment, and logs an error for
//! staff (Sentry) naming the customer, instead of ignoring it and billing someone with no organization every month.

use laravel::db;
use serde_json::Value;

use super::stripe::{self, Method};

/// Expire every open Checkout session of `customer`, so none completes once its organization is gone.
///
/// # Errors
/// When Stripe can't be reached or refuses: the organization isn't deleted then.
pub async fn expire_open_checkouts(key: &str, customer: &str) -> laravel::Result<usize> {
    let open = stripe::get(
        key,
        "checkout/sessions",
        &[("customer", customer.to_string()), ("status", "open".into()), ("limit", "100".into())],
    )
    .await?;
    let mut expired = 0;
    for session in open["data"].as_array().map(Vec::as_slice).unwrap_or_default() {
        if let Some(id) = session["id"].as_str() {
            stripe::post(key, &format!("checkout/sessions/{id}/expire"), &[]).await?;
            expired += 1;
        }
    }
    Ok(expired)
}

/// The subscription a webhook event creates for an organization that no longer exists: its metadata names an
/// organization ID no row has, and it sells one of the plans. `None` for anything else.
///
/// # Errors
/// On a database error.
pub async fn orphaned(kind: &str, object: &Value) -> laravel::Result<Option<String>> {
    let subscription = match kind {
        "checkout.session.completed" if object["mode"] == "subscription" => object["subscription"].as_str(),
        "customer.subscription.created" | "customer.subscription.updated" => {
            if !ours(object) || object["status"] == "canceled" {
                return Ok(None);
            }
            object["id"].as_str()
        }
        _ => None,
    };
    let Some(subscription) = subscription else { return Ok(None) };
    let Some(org_id) = object["metadata"]["organization_id"].as_str().and_then(|s| s.parse::<i64>().ok()) else {
        return Ok(None);
    };
    let exists: Option<bool> =
        db::query!("SELECT EXISTS (SELECT 1 FROM organizations WHERE id = {org_id})").scalar().await?;
    Ok((exists == Some(false)).then(|| subscription.to_string()))
}

/// Whether a Stripe subscription object sells one of the plans (a `fleetlayer_<plan>_monthly` price).
fn ours(subscription: &Value) -> bool {
    let items = subscription["items"]["data"].as_array().map(Vec::as_slice).unwrap_or_default();
    items.iter().any(|i| i["price"]["lookup_key"].as_str().and_then(stripe::plan_for_lookup_key).is_some())
}

/// Cancel `subscription` at once and refund its first payment, logging an error for staff either way. A subscription
/// that sells none of the plans (another product's, on a shared Stripe account) is left alone.
///
/// # Errors
/// When Stripe can't be reached or refuses: the webhook answers an error, and Stripe sends the event again.
pub async fn cancel(key: &str, subscription: &str) -> laravel::Result<()> {
    let sub =
        stripe::get(key, &format!("subscriptions/{subscription}"), &[("expand[]", "latest_invoice".into())]).await?;
    let customer = sub["customer"].as_str().unwrap_or_default().to_string();
    if !ours(&sub) {
        tracing::warn!(subscription, customer, "a subscription for a missing organization sells no plan: left alone");
        return Ok(());
    }
    if sub["status"] != "canceled" {
        stripe::request(key, Method::Delete, &format!("subscriptions/{subscription}"), &[], None).await?;
    }
    let invoice = &sub["latest_invoice"];
    // The payment's intent: on the invoice in older API versions, under its payments in newer ones
    let intent = invoice["payment_intent"]
        .as_str()
        .or_else(|| invoice["payments"]["data"][0]["payment"]["payment_intent"].as_str());
    let paid = invoice["amount_paid"].as_i64().unwrap_or(0) > 0;
    let refunded = match (intent, paid) {
        (Some(intent), true) => {
            // Refunded already (an event sent again past Stripe's day of idempotency): done, not an error to retry
            let query = [("payment_intent", intent.to_string()), ("limit", "1".into())];
            let refunds = stripe::get(key, "refunds", &query).await?;
            if refunds["data"].as_array().is_some_and(|d| !d.is_empty()) {
                "refunded before"
            } else {
                let idempotency = format!("orphan-refund-{intent}");
                let form = [("payment_intent", intent.to_string())];
                stripe::request(key, Method::Post, "refunds", &form, Some(&idempotency)).await?;
                "refunded"
            }
        }
        (None, true) => "NOT refunded (no payment intent found): refund it by hand",
        (_, false) => "nothing was paid",
    };
    tracing::error!(
        subscription,
        customer,
        invoice = invoice["id"].as_str(),
        refunded,
        "a subscription for a deleted organization: cancelled"
    );
    Ok(())
}
