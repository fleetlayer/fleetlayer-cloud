//! Stripe's API, and the catalog billing uses, ported from today's server. Everything is a Stripe Product and Price,
//! created on first use: each plan's product has a fixed ID (`fleetlayer_<plan>`), its monthly price is found by lookup
//! key (`fleetlayer_<plan>_monthly`; a changed amount gets a new price, which takes the key), and the customer portal
//! configuration is the one marked `metadata[fleetlayer]`, and the beta's coupon has a fixed ID too. Stripe Tax is on
//! everywhere, with billing addresses and tax IDs collected. From VisualCI (Apache-2.0, changed: a product per hosted
//! plan, the beta coupon, no credit pack).

use laravel::db;
use laravel::http::client;
use serde_json::Value;
use tokio::sync::OnceCell;

use super::{BETA_COUPON, LEGACY_PLANS, PLANS, Plan, STORAGE_PACK};

/// Product tax code: Software as a service (SaaS), business use.
const TAX_CODE: &str = "txcd_10103001";
/// Marks the customer portal configuration this code manages.
const PORTAL_MARKER: &str = "fleetlayer";

/// The Stripe API version every call asks for, and the one the webhook endpoint must send its events in: the shapes
/// billing reads are this version's, whatever the account's default. A newer one is taken by hand, at least 7 days
/// after its release, after checking every field billing reads against Stripe's changelog (the e2e tests' fake Stripe
/// answers in this version's shapes and refuses a call that asks for another).
pub const API_VERSION: &str = "2026-11-18.endive";

/// A Stripe API call: GET with a query, POST with a form, or DELETE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Delete,
}

/// Call Stripe's API. `idempotency_key` makes a retried request return the first result instead of acting again.
///
/// # Errors
/// When Stripe can't be reached or refuses the request.
pub async fn request(
    key: &str,
    method: Method,
    path: &str,
    form: &[(&str, String)],
    idempotency_key: Option<&str>,
) -> laravel::Result<Value> {
    // Every call comes through here: Stripe's API, or the end-to-end tests' stand-in (`Stripe::api`)
    let config = laravel::config();
    let url = format!("{}/{path}", config.section::<crate::config::Stripe>().api(&config.app.env));
    let pending = match method {
        Method::Get => client::get(url).query(form),
        Method::Post => client::post(url).form(form),
        Method::Delete => client::delete(url).query(form),
    };
    let mut pending = pending.basic_auth(key, "").accept_json().header("Stripe-Version", API_VERSION);
    if let Some(k) = idempotency_key {
        pending = pending.header("Idempotency-Key", k);
    }
    let response = pending.await?;
    let body: Value = response.json().unwrap_or_default();
    if !response.successful() {
        if response.status() == 402 {
            return Err(laravel::abort_with(402, declined(&body)));
        }
        return Err(laravel::Error::msg(format!("Stripe: HTTP {}: {}", response.status(), body["error"]["message"])));
    }
    Ok(body)
}

/// What to tell the person when Stripe refused a payment (HTTP 402): its own reason, which names no card details.
fn declined(body: &Value) -> String {
    let reason = body["error"]["message"].as_str().unwrap_or("the payment was declined");
    format!("{reason} Nothing was changed: update the card under Payment methods and try again.")
}

/// # Errors
/// When Stripe can't be reached or refuses the request.
pub async fn post(key: &str, path: &str, form: &[(&str, String)]) -> laravel::Result<Value> {
    request(key, Method::Post, path, form, None).await
}

/// # Errors
/// When Stripe can't be reached or refuses the request.
pub async fn get(key: &str, path: &str, query: &[(&str, String)]) -> laravel::Result<Value> {
    request(key, Method::Get, path, query, None).await
}

/// A plan's Stripe product ID.
#[must_use]
pub fn product_id(plan: &Plan) -> String {
    format!("fleetlayer_{}", plan.id)
}

/// A plan's monthly price's lookup key; the webhook reads the plan back from it.
#[must_use]
pub fn price_lookup_key(plan: &Plan) -> String {
    format!("fleetlayer_{}_monthly", plan.id)
}

/// The storage add-on's product ID and monthly price's lookup key.
pub const STORAGE_PRODUCT: &str = "fleetlayer_storage";
pub const STORAGE_PRICE: &str = "fleetlayer_storage_monthly";

/// The plan a price's lookup key names: a plan's own, or a legacy plan's (`fleetlayer_team_monthly`), which counts as
/// the plan anyone can choose now.
#[must_use]
pub fn plan_for_lookup_key(key: &str) -> Option<Plan> {
    if let Some(plan) = PLANS.iter().find(|p| price_lookup_key(p) == key) {
        return Some(*plan);
    }
    let legacy = key.strip_prefix("fleetlayer_").and_then(|k| k.strip_suffix("_monthly"));
    legacy.filter(|id| LEGACY_PLANS.contains(id)).and_then(super::plan_by_id)
}

/// Whether a price's lookup key is a plan's current price (not a legacy plan's).
#[must_use]
pub fn current_plan_price(key: &str) -> bool {
    PLANS.iter().any(|p| price_lookup_key(p) == key)
}

/// The Stripe objects billing uses, by ID.
#[derive(Clone, Debug)]
pub struct Catalog {
    /// Each plan's monthly price, by plan ID.
    pub prices: Vec<(&'static str, String)>,
    /// The storage add-on's monthly price (per pack).
    pub storage_price: String,
    pub portal_configuration: String,
    /// The beta's coupon (`BETA_COUPON`).
    pub beta_coupon: String,
}

impl Catalog {
    /// The monthly price of the plan `id`.
    #[must_use]
    pub fn price(&self, id: &str) -> Option<&str> {
        self.prices.iter().find(|(p, _)| *p == id).map(|(_, price)| price.as_str())
    }
}

static CATALOG: OnceCell<Catalog> = OnceCell::const_new();

/// The catalog, created in Stripe the first time it's needed in this process.
///
/// # Errors
/// When Stripe can't be reached or refuses a request.
pub async fn catalog(key: &str) -> laravel::Result<&'static Catalog> {
    CATALOG.get_or_try_init(|| ensure_catalog(key)).await
}

/// Creates or updates the products, prices and portal configuration. Safe to run any number of times.
///
/// # Errors
/// When Stripe can't be reached or refuses a request.
pub async fn ensure_catalog(key: &str) -> laravel::Result<Catalog> {
    let mut prices = Vec::new();
    for plan in PLANS {
        let product = product_id(plan);
        ensure_product(key, &product, &format!("Fleetlayer {}", plan.name)).await?;
        prices.push((plan.id, ensure_price(key, &price_lookup_key(plan), &product, plan.price_cents).await?));
    }
    ensure_product(key, STORAGE_PRODUCT, &format!("Fleetlayer storage: {} GB", STORAGE_PACK.gb)).await?;
    let storage_price = ensure_price(key, STORAGE_PRICE, STORAGE_PRODUCT, STORAGE_PACK.price_cents).await?;
    let portal_configuration = ensure_portal(key).await?;
    let beta_coupon = ensure_coupon(key).await?;
    tracing::info!(?prices, storage_price, portal_configuration, beta_coupon, "Stripe catalog ready");
    Ok(Catalog { prices, storage_price, portal_configuration, beta_coupon })
}

/// The beta's coupon, created with its fixed ID the first time: half off the plan's product (not storage) for 12
/// months. Stripe never changes a coupon's terms, so one with other terms (another discount or length, other
/// products, or no longer valid) is an error to sort out by hand.
async fn ensure_coupon(key: &str) -> laravel::Result<String> {
    let c = BETA_COUPON;
    let product = product_id(&PLANS[0]);
    let expand = ("expand[]", "applies_to".to_string());
    let existing = match get(key, &format!("coupons/{}", c.id), std::slice::from_ref(&expand)).await {
        Ok(found) => found,
        Err(_) => {
            let form = [
                ("id", c.id.to_string()),
                ("name", c.name.to_string()),
                ("percent_off", c.percent_off.to_string()),
                ("duration", "repeating".to_string()),
                ("duration_in_months", c.months.to_string()),
                ("applies_to[products][0]", product.clone()),
                expand,
            ];
            post(key, "coupons", &form).await?
        }
    };
    let same = existing["percent_off"].as_f64().is_some_and(|p| (p - c.percent_off).abs() < 1e-9)
        && existing["duration"] == "repeating"
        && existing["duration_in_months"].as_i64() == Some(c.months)
        && existing["valid"].as_bool() != Some(false)
        && existing["applies_to"]["products"].as_array().is_some_and(|p| p.len() == 1 && p[0] == product.as_str());
    if !same {
        return Err(laravel::Error::msg(format!("Stripe: coupon {} has other terms than the beta's", c.id)));
    }
    Ok(c.id.to_string())
}

async fn ensure_product(key: &str, id: &str, name: &str) -> laravel::Result<()> {
    let form = [("name", name.to_string()), ("tax_code", TAX_CODE.to_string())];
    if get(key, &format!("products/{id}"), &[]).await.is_ok() {
        post(key, &format!("products/{id}"), &form).await?;
    } else {
        let mut create = vec![("id", id.to_string())];
        create.extend(form);
        post(key, "products", &create).await?;
    }
    Ok(())
}

/// The active price with this lookup key, or a new one that takes the key when the amount changed.
///
/// Changing a plan's price strands existing subscriptions on the old price, which loses its lookup key: the webhook
/// would no longer recognise them and the seat sync would fail for them. Before changing [`super::CLOUD`]'s amount,
/// decide how existing subscribers move (keep the old key recognised, as `LEGACY_PLANS` does, or migrate them).
async fn ensure_price(key: &str, lookup_key: &str, product: &str, cents: i64) -> laravel::Result<String> {
    let found = get(key, "prices", &[("lookup_keys[]", lookup_key.to_string()), ("active", "true".into())]).await?;
    if let Some(price) = found["data"].as_array().and_then(|d| d.first()) {
        let same = price["unit_amount"].as_i64() == Some(cents)
            && price["product"].as_str() == Some(product)
            && price["recurring"]["interval"] == "month";
        if same && let Some(id) = price["id"].as_str() {
            return Ok(id.to_string());
        }
    }
    let form = vec![
        ("product", product.to_string()),
        ("currency", "usd".to_string()),
        ("unit_amount", cents.to_string()),
        ("tax_behavior", "exclusive".to_string()),
        ("lookup_key", lookup_key.to_string()),
        ("transfer_lookup_key", "true".to_string()),
        ("recurring[interval]", "month".to_string()),
    ];
    let price = post(key, "prices", &form).await?;
    price["id"].as_str().map(str::to_string).ok_or_else(|| laravel::Error::msg("Stripe: a price without an id"))
}

/// The customer portal: update the card, name, address and tax ID, see invoices, and cancel at the end of the period.
/// Switching plans and storage packs happen in the app (`routes`): the portal can't change a subscription with more
/// than one item, which storage packs make.
async fn ensure_portal(key: &str) -> laravel::Result<String> {
    let form = vec![
        ("business_profile[headline]", "Fleetlayer billing".to_string()),
        ("features[customer_update][enabled]", "true".to_string()),
        ("features[customer_update][allowed_updates][]", "email".to_string()),
        ("features[customer_update][allowed_updates][]", "name".to_string()),
        ("features[customer_update][allowed_updates][]", "address".to_string()),
        ("features[customer_update][allowed_updates][]", "tax_id".to_string()),
        ("features[invoice_history][enabled]", "true".to_string()),
        ("features[payment_method_update][enabled]", "true".to_string()),
        ("features[subscription_cancel][enabled]", "true".to_string()),
        ("features[subscription_cancel][mode]", "at_period_end".to_string()),
        ("features[subscription_update][enabled]", "false".to_string()),
        ("metadata[fleetlayer]", "billing".to_string()),
    ];
    let existing =
        get(key, "billing_portal/configurations", &[("active", "true".into()), ("limit", "100".into())]).await?;
    let ours = existing["data"]
        .as_array()
        .and_then(|d| d.iter().find(|c| c["metadata"][PORTAL_MARKER].is_string()))
        .and_then(|c| c["id"].as_str().map(str::to_string));
    let config = match ours {
        Some(id) => post(key, &format!("billing_portal/configurations/{id}"), &form).await?,
        None => post(key, "billing_portal/configurations", &form).await?,
    };
    config["id"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| laravel::Error::msg("Stripe: a portal configuration without an id"))
}

/// The organization's Stripe customer, created (named after the organization, billed to `email`) the first time it
/// pays for anything.
///
/// # Errors
/// On a database error, or when Stripe can't be reached.
pub async fn ensure_customer(key: &str, org_id: i64, email: &str) -> laravel::Result<String> {
    let row = db::query!("SELECT name, slug, stripe_customer_id FROM organizations WHERE id = {org_id}")
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
    if let Some(id) = row.try_get::<Option<String>>("stripe_customer_id")? {
        return Ok(id);
    }
    let (name, slug): (String, String) = (row.try_get("name")?, row.try_get("slug")?);
    let form = [
        ("name", name),
        ("email", email.to_string()),
        ("metadata[organization_id]", org_id.to_string()),
        ("metadata[organization]", slug),
    ];
    let idempotency = format!("fleetlayer-customer-{org_id}");
    let customer = request(key, Method::Post, "customers", &form, Some(&idempotency)).await?;
    let id = customer["id"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| laravel::Error::msg("Stripe: a customer without an id"))?;
    db::query!("UPDATE organizations SET stripe_customer_id = {id}, updated_at = now() WHERE id = {org_id}")
        .update()
        .await?;
    Ok(id)
}

/// What every Checkout session sends for tax: Stripe Tax, the billing address, tax IDs, and both saved on the customer.
#[must_use]
pub fn checkout_tax_fields() -> Vec<(&'static str, String)> {
    vec![
        ("automatic_tax[enabled]", "true".to_string()),
        ("billing_address_collection", "required".to_string()),
        ("tax_id_collection[enabled]", "true".to_string()),
        ("customer_update[address]", "auto".to_string()),
        ("customer_update[name]", "auto".to_string()),
    ]
}

/// A webhook endpoint that sends to the app (its URL ends in `/webhooks/stripe`): its ID, URL and the API version
/// its events come in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub id: String,
    pub url: String,
    pub api_version: Option<String>,
}

impl Endpoint {
    /// Whether its events come in [`API_VERSION`]. One made without a version sends the account's default, which
    /// can change under it; Stripe can't change an endpoint's version afterwards, so a wrong one is made again.
    #[must_use]
    pub fn pinned(&self) -> bool {
        self.api_version.as_deref() == Some(API_VERSION)
    }
}

/// The account's webhook endpoints that send to the app.
///
/// # Errors
/// When Stripe can't be reached or refuses the request.
pub async fn app_endpoints(key: &str) -> laravel::Result<Vec<Endpoint>> {
    let listed = get(key, "webhook_endpoints", &[("limit", "100".into())]).await?;
    Ok(listed["data"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|e| {
            let url = e["url"].as_str()?;
            url.trim_end_matches('/').ends_with("/webhooks/stripe").then(|| Endpoint {
                id: e["id"].as_str().unwrap_or_default().to_string(),
                url: url.to_string(),
                api_version: e["api_version"].as_str().map(str::to_string),
            })
        })
        .collect())
}
