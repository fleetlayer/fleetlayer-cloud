//! The billing page's routes (`/api/ui/...`, the web app's session), ported from today's server: the plans, Checkout
//! for a plan, Stripe's customer portal, cancelling and resuming renewal, payment methods and invoices. Only an
//! organization's admins and its billing owner choose the plan and pay; another member gets a 403, anyone else a 404.
//! Cancelling renewal needs only the login (design §2: a lost device never keeps charges going). From VisualCI
//! (Apache-2.0, changed: hosted plans with a trial; no credit packs or automatic reloads).

use laravel::auth::Authenticated;
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use super::stripe::{self, Method, catalog, checkout_tax_fields, ensure_customer};
use super::{PLANS, PRICES_DECIDED, STAFF, TRIAL_DAYS, live_status, plan_by_id};
use crate::config::HostUrls;
use crate::config::Stripe;
use crate::models::User;

/// The routes, on the `web` group.
pub fn routes(route: &mut Router) {
    route.get("/api/ui/billing/plans", plans);
    route.post("/api/ui/orgs/{org}/billing/checkout", checkout);
    route.post("/api/ui/orgs/{org}/billing/portal", portal);
    route.post("/api/ui/orgs/{org}/billing/cancel", cancel);
    route.post("/api/ui/orgs/{org}/billing/resume", resume);
    route.get("/api/ui/orgs/{org}/billing/payment-methods", payment_methods);
    route.post("/api/ui/orgs/{org}/billing/payment-methods/setup", add_payment_method);
    route.post("/api/ui/orgs/{org}/billing/payment-methods/{id}/default", default_payment_method);
    route.delete("/api/ui/orgs/{org}/billing/payment-methods/{id}", remove_payment_method);
    route.get("/api/ui/orgs/{org}/billing/invoices", invoices);
}

/// An organization as billing reads it.
struct BillingOrg {
    id: i64,
    slug: String,
    plan: String,
    customer: Option<String>,
    subscription: Option<String>,
    status: Option<String>,
    /// Seconds left in its trial (0 when it's over).
    trial_left: i64,
    trial_ends: i64,
}

/// The organization, when the user manages its billing: one of its admins, or its billing owner.
async fn billing_org(user: &User, slug: &str) -> laravel::Result<BillingOrg> {
    let user_id = user.id;
    let row = db::query!(
        "SELECT o.id, o.slug, o.plan, o.stripe_customer_id, o.stripe_subscription_id, o.subscription_status, \
           GREATEST(0, extract(epoch FROM o.trial_ends_at - now()))::bigint AS trial_left, \
           extract(epoch FROM o.trial_ends_at)::bigint AS trial_ends, m.role \
         FROM organizations o LEFT JOIN memberships m ON m.organization_id = o.id AND m.user_id = {user_id} \
         WHERE o.slug = {slug}"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::abort(404))?;
    let id: i64 = row.try_get("id")?;
    let role = row.try_get::<Option<String>>("role")?.as_deref().and_then(crate::auth::Role::parse);
    if role.is_none() {
        return Err(laravel::abort(404));
    }
    if !crate::auth::billing_owner::may_manage(user_id, role, id).await? {
        return Err(laravel::abort_with(403, "only admins and the billing owner manage billing"));
    }
    Ok(BillingOrg {
        id,
        slug: row.try_get("slug")?,
        plan: row.try_get("plan")?,
        customer: row.try_get("stripe_customer_id")?,
        subscription: row.try_get("stripe_subscription_id")?,
        status: row.try_get("subscription_status")?,
        trial_left: row.try_get("trial_left")?,
        trial_ends: row.try_get("trial_ends")?,
    })
}

/// Stripe's secret key, or a 400 when payments aren't set up.
fn key(stripe: &Stripe) -> laravel::Result<&str> {
    stripe
        .secret_key
        .as_deref()
        .filter(|k| !k.is_empty())
        .ok_or_else(|| laravel::abort_with(400, "payments aren't set up yet"))
}

fn app_url(app: &HostUrls) -> String {
    app.app_url().to_string()
}

/// `GET /api/ui/billing/plans`: the plans anyone can choose, the trial's length, and whether they can be bought. A
/// price shows only once it's decided, or with a test key (where the placeholders can be tried).
pub async fn plans(stripe: laravel::config::Section<Stripe>) -> Json<Value> {
    let show_prices = PRICES_DECIDED || stripe.live() == Some(false);
    let plans: Vec<Value> = PLANS
        .iter()
        .map(|p| {
            json!({ "id": p.id, "name": p.name, "summary": p.summary,
                    "price_cents": show_prices.then_some(p.price_cents) })
        })
        .collect();
    Json(json!({
        "plans": plans,
        "trial_days": TRIAL_DAYS,
        "prices_decided": PRICES_DECIDED,
        "stripe_enabled": stripe.can_sell(),
    }))
}

#[laravel::input]
#[validate(authenticated)]
pub struct CheckoutParams {
    #[validate(required)]
    plan: String,
}

/// Stripe asks for a Checkout trial to end at least two days ahead; a shorter remainder is charged at once.
const MIN_CHECKOUT_TRIAL_SECONDS: i64 = 2 * 24 * 3600 + 3600;

/// `POST /api/ui/orgs/{org}/billing/checkout`: Stripe Checkout for a plan (flexible billing mode, Stripe Tax). During
/// the trial, the subscription starts with the trial's remaining days, so nothing is charged before it ends.
pub async fn checkout(
    Authenticated(user): Authenticated<User>,
    Params(org): Params<String>,
    stripe: laravel::config::Section<Stripe>,
    app: laravel::config::Section<HostUrls>,
    Valid(p): Valid<CheckoutParams>,
) -> laravel::Result<Json<Value>> {
    let key = key(&stripe)?;
    let plan = plan_by_id(&p.plan)
        .filter(|plan| plan.id != STAFF.id)
        .ok_or_else(|| laravel::abort_with(400, "the plans are solo, team and company"))?;
    let org = billing_org(&user, &org).await?;
    if !stripe.can_sell() {
        return Err(laravel::abort_with(400, "the plans' prices aren't set yet"));
    }
    if org.plan == STAFF.id {
        return Err(laravel::abort_with(400, "this organization is on the Staff plan"));
    }
    if org.subscription.is_some() && live_status(org.status.as_deref()) {
        return Err(laravel::abort_with(
            400,
            "this organization has a subscription: change its plan in Manage billing",
        ));
    }
    let catalog = catalog(key).await?;
    let price = catalog.price(plan.id).ok_or_else(|| laravel::Error::msg("no price for the plan"))?.to_string();
    let customer = ensure_customer(key, org.id, &user.email).await?;
    let base = format!("{}/{}/billing", app_url(&app), org.slug);
    let mut form = vec![
        ("mode", "subscription".to_string()),
        ("customer", customer),
        ("success_url", format!("{base}?checkout=success")),
        ("cancel_url", format!("{base}?checkout=cancelled")),
        ("client_reference_id", org.id.to_string()),
        ("line_items[0][price]", price),
        ("line_items[0][quantity]", "1".to_string()),
        ("metadata[organization_id]", org.id.to_string()),
        ("metadata[plan]", plan.id.to_string()),
        ("subscription_data[metadata][organization_id]", org.id.to_string()),
        ("subscription_data[billing_mode][type]", "flexible".to_string()),
    ];
    if org.trial_left >= MIN_CHECKOUT_TRIAL_SECONDS {
        form.push(("subscription_data[trial_end]", org.trial_ends.to_string()));
    }
    form.extend(checkout_tax_fields());
    let body = stripe::post(key, "checkout/sessions", &form).await?;
    Ok(Json(json!({ "url": body["url"] })))
}

/// Set whether organization `org`'s subscription stops at the end of the period, in Stripe and here (its webhook
/// confirms it later).
async fn set_cancel(user: &User, org: &str, stripe: &Stripe, cancel: bool) -> laravel::Result<Json<Value>> {
    let key = key(stripe)?;
    let org = billing_org(user, org).await?;
    let Some(subscription) = org.subscription.clone().filter(|_| live_status(org.status.as_deref())) else {
        return Err(laravel::abort_with(400, "this organization has no subscription"));
    };
    let body = stripe::request(
        key,
        Method::Post,
        &format!("subscriptions/{subscription}"),
        &[("cancel_at_period_end", cancel.to_string())],
        None,
    )
    .await?;
    let (id, cancelling) = (org.id, body["cancel_at_period_end"].as_bool().unwrap_or(cancel));
    db::query!("UPDATE organizations SET cancel_at_period_end = {cancelling}, updated_at = now() WHERE id = {id}")
        .update()
        .await?;
    tracing::info!(org_id = id, cancelling, by = user.id, "renewal changed");
    Ok(Json(json!({ "cancel_at_period_end": cancelling })))
}

/// `POST /api/ui/orgs/{org}/billing/cancel` (admins and the billing owner, the login alone): the subscription stops
/// at the end of the period; nothing more is charged. Nothing is deleted.
pub async fn cancel(
    Authenticated(user): Authenticated<User>,
    Params(org): Params<String>,
    stripe: laravel::config::Section<Stripe>,
) -> laravel::Result<Json<Value>> {
    set_cancel(&user, &org, &stripe, true).await
}

/// `POST /api/ui/orgs/{org}/billing/resume`: undo a cancellation before the period ends.
pub async fn resume(
    Authenticated(user): Authenticated<User>,
    Params(org): Params<String>,
    stripe: laravel::config::Section<Stripe>,
) -> laravel::Result<Json<Value>> {
    set_cancel(&user, &org, &stripe, false).await
}

/// Stripe's customer portal: change the card, name, address, tax ID and plan, see invoices, cancel at the end of the
/// period.
pub async fn portal(
    Authenticated(user): Authenticated<User>,
    Params(org): Params<String>,
    stripe: laravel::config::Section<Stripe>,
    app: laravel::config::Section<HostUrls>,
) -> laravel::Result<Json<Value>> {
    let key = key(&stripe)?;
    let org = billing_org(&user, &org).await?;
    // The portal's configuration lists the plans' prices: none are made with a live key until they're decided
    if !stripe.can_sell() {
        return Err(laravel::abort_with(400, "the plans' prices aren't set yet"));
    }
    let Some(customer) = org.customer.clone() else {
        return Err(laravel::abort_with(400, "this organization hasn't paid for anything yet"));
    };
    let catalog = catalog(key).await?;
    let form = [
        ("customer", customer),
        ("configuration", catalog.portal_configuration.clone()),
        ("return_url", format!("{}/{}/billing", app_url(&app), org.slug)),
    ];
    let body = stripe::post(key, "billing_portal/sessions", &form).await?;
    Ok(Json(json!({ "url": body["url"] })))
}

/// The customer's default payment method (its ID), as invoices use it.
async fn default_method(key: &str, customer: &str) -> laravel::Result<Option<String>> {
    let c = stripe::get(key, &format!("customers/{customer}"), &[]).await?;
    let d = &c["invoice_settings"]["default_payment_method"];
    Ok(d.as_str().map(str::to_string).or_else(|| d["id"].as_str().map(str::to_string)))
}

/// A payment method, checked to be this customer's before anything is done with it.
async fn own_method(key: &str, customer: &str, id: &str) -> laravel::Result<Value> {
    let prefixed = id.starts_with("pm_") || id.starts_with("card_") || id.starts_with("src_");
    // It goes into a Stripe API path: letters, digits and underscores only.
    if !prefixed || id.len() > 255 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(laravel::abort(404));
    }
    let pm = stripe::get(key, &format!("payment_methods/{id}"), &[]).await.map_err(|_| laravel::abort(404))?;
    if pm["customer"].as_str() != Some(customer) {
        return Err(laravel::abort(404));
    }
    Ok(pm)
}

/// The organization's saved payment methods: cards (brand, last 4, expiry) and others by type, the default marked.
/// A first card (just added in Checkout's setup mode) becomes the default.
pub async fn payment_methods(
    Authenticated(user): Authenticated<User>,
    Params(org): Params<String>,
    stripe: laravel::config::Section<Stripe>,
) -> laravel::Result<Json<Value>> {
    let key = key(&stripe)?;
    let org = billing_org(&user, &org).await?;
    let Some(customer) = org.customer else { return Ok(Json(json!({ "methods": [] }))) };
    let mut default = default_method(key, &customer).await?;
    let list = stripe::get(key, &format!("customers/{customer}/payment_methods"), &[("limit", "100".into())]).await?;
    if default.is_none()
        && let Some(newest) = list["data"][0]["id"].as_str()
    {
        stripe::post(
            key,
            &format!("customers/{customer}"),
            &[("invoice_settings[default_payment_method]", newest.to_string())],
        )
        .await?;
        default = Some(newest.to_string());
    }
    let methods: Vec<Value> = list["data"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| {
            let kind = m["type"].as_str().unwrap_or("");
            let card = &m["card"];
            json!({
                "id": m["id"], "type": kind, "brand": card["brand"],
                "last4": card["last4"].as_str().or_else(|| m[kind]["last4"].as_str()),
                "exp_month": card["exp_month"], "exp_year": card["exp_year"],
                "default": m["id"].as_str() == default.as_deref(),
            })
        })
        .collect();
    Ok(Json(json!({ "methods": methods })))
}

/// "Add payment method": Stripe Checkout in setup mode, back to the Payment methods tab.
pub async fn add_payment_method(
    Authenticated(user): Authenticated<User>,
    Params(org): Params<String>,
    stripe: laravel::config::Section<Stripe>,
    app: laravel::config::Section<HostUrls>,
) -> laravel::Result<Json<Value>> {
    let key = key(&stripe)?;
    let org = billing_org(&user, &org).await?;
    let customer = ensure_customer(key, org.id, &user.email).await?;
    let back = format!("{}/{}/billing/payment-methods", app_url(&app), org.slug);
    let form = [
        ("mode", "setup".to_string()),
        ("customer", customer),
        ("currency", "usd".to_string()),
        ("success_url", format!("{back}?added=1")),
        ("cancel_url", back),
        ("metadata[organization_id]", org.id.to_string()),
    ];
    let session = stripe::post(key, "checkout/sessions", &form).await?;
    Ok(Json(json!({ "url": session["url"] })))
}

/// "Make default": invoices charge it from now on, and the subscription too.
pub async fn default_payment_method(
    Authenticated(user): Authenticated<User>,
    Params((org, id)): Params<(String, String)>,
    stripe: laravel::config::Section<Stripe>,
) -> laravel::Result<Json<Value>> {
    let key = key(&stripe)?;
    let org = billing_org(&user, &org).await?;
    let customer = org.customer.ok_or_else(|| laravel::abort(404))?;
    own_method(key, &customer, &id).await?;
    stripe::post(key, &format!("customers/{customer}"), &[("invoice_settings[default_payment_method]", id.clone())])
        .await?;
    if let Some(sub) = &org.subscription {
        stripe::post(key, &format!("subscriptions/{sub}"), &[("default_payment_method", id)]).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

/// "Remove": detach a payment method. The default can't go while a subscription needs it.
pub async fn remove_payment_method(
    Authenticated(user): Authenticated<User>,
    Params((org, id)): Params<(String, String)>,
    stripe: laravel::config::Section<Stripe>,
) -> laravel::Result<Json<Value>> {
    let key = key(&stripe)?;
    let org = billing_org(&user, &org).await?;
    let customer = org.customer.ok_or_else(|| laravel::abort(404))?;
    own_method(key, &customer, &id).await?;
    if org.subscription.is_some()
        && live_status(org.status.as_deref())
        && default_method(key, &customer).await?.as_deref() == Some(id.as_str())
    {
        return Err(laravel::abort_with(400, "make another card the default first: the subscription charges this one"));
    }
    stripe::request(key, Method::Post, &format!("payment_methods/{id}/detach"), &[], None).await?;
    Ok(Json(json!({ "ok": true })))
}

#[laravel::query]
pub struct InvoicesQuery {
    /// Stripe's cursor: the last invoice ID of the previous page.
    after: Option<String>,
}

/// The organization's Stripe invoices, newest first, 20 at a time, with their PDFs and hosted pages.
pub async fn invoices(
    Authenticated(user): Authenticated<User>,
    Params(org): Params<String>,
    stripe: laravel::config::Section<Stripe>,
    Query(q): Query<InvoicesQuery>,
) -> laravel::Result<Json<Value>> {
    let key = key(&stripe)?;
    let org = billing_org(&user, &org).await?;
    let Some(customer) = org.customer else { return Ok(Json(json!({ "invoices": [], "has_more": false }))) };
    let mut query = vec![("customer", customer), ("limit", "20".to_string())];
    if let Some(after) = q.after.filter(|a| a.starts_with("in_")) {
        query.push(("starting_after", after));
    }
    let list = stripe::get(key, "invoices", &query).await?;
    let invoices: Vec<Value> = list["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["status"].as_str() != Some("draft"))
        .map(|i| {
            let description = i["lines"]["data"][0]["description"].as_str().or_else(|| i["description"].as_str());
            json!({
                "id": i["id"], "number": i["number"], "created": i["created"], "description": description,
                "total": i["total"], "currency": i["currency"], "status": i["status"],
                "pdf": i["invoice_pdf"], "url": i["hosted_invoice_url"],
            })
        })
        .collect();
    Ok(Json(json!({ "invoices": invoices, "has_more": list["has_more"] })))
}
