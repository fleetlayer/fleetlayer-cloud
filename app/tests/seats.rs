//! The plan's seats (sc-9579): every member counts, read-only ones too; the seat sync brings a live subscription's
//! quantity to the member count (moving a legacy plan's price onto the plan's), prorated at once, and leaves alone
//! what's already right, Staff, and organizations without a live subscription. Storage is pooled per person, and the
//! beta's coupon goes on Checkout while sign-ups are closed.

use app::testing::fixtures::user_in;
use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;

const KEY: &str = "sk_test_x";

fn with_stripe_key() -> Application {
    app::testing::configure()
        .with_envs([("FLEETLAYER_STRIPE_SECRET_KEY", KEY), ("FLEETLAYER_APP_URL", "https://app.fleetlayer.test")])
        .create()
}

fn in_the_beta() -> Application {
    app::testing::configure()
        .with_envs([
            ("FLEETLAYER_STRIPE_SECRET_KEY", KEY),
            ("FLEETLAYER_APP_URL", "https://app.fleetlayer.test"),
            ("FLEETLAYER_WAITLIST", "true"),
        ])
        .create()
}

/// Every other Stripe call (the catalog, the coupon) answers with this.
fn anything() -> serde_json::Value {
    json!({ "id": "price_x", "url": "https://x.test", "data": [],
            "percent_off": 50.0, "duration": "repeating", "duration_in_months": 12, "valid": true, "applies_to": { "products": ["fleetlayer_cloud"] } })
}

async fn org(slug: &str, plan: &str, subscription: Option<&str>) -> laravel::Result<i64> {
    Ok(db::query!(
        "INSERT INTO organizations (pid, slug, name, plan, stripe_subscription_id, subscription_status, created_at, \
           updated_at) \
         VALUES (gen_random_uuid(), {slug}, {slug}, {plan}, {subscription}, \
           CASE WHEN {subscription}::text IS NULL THEN NULL ELSE 'active' END, now(), now()) RETURNING id"
    )
    .scalar()
    .await?
    .expect("an id"))
}

fn sub(quantity: i64, lookup_key: &str) -> serde_json::Value {
    json!({ "id": "sub_1", "items": { "data": [
        { "id": "si_plan", "quantity": quantity, "price": { "lookup_key": lookup_key } },
        { "id": "si_storage", "quantity": 2, "price": { "lookup_key": "fleetlayer_storage_monthly" } } ] } })
}

async fn seats(org: i64) -> laravel::Result<Option<i32>> {
    Ok(db::query!("SELECT seats FROM organizations WHERE id = {org}").scalar::<Option<i32>>().await?.flatten())
}

#[laravel::test(app = with_stripe_key)]
async fn the_seats_follow_the_members(_app: Application) -> laravel::Result<()> {
    let acme = org("acme", "cloud", Some("sub_1")).await?;
    user_in(acme, "admin@example.com", "admin").await?;
    let reader = user_in(acme, "reader@example.com", "read").await?;
    // Left alone: Staff, and an organization with no subscription
    let staff = org("docspring", "staff", Some("sub_staff")).await?;
    user_in(staff, "staff@example.com", "admin").await?;
    let trial = org("trial", "none", None).await?;
    user_in(trial, "new@example.com", "admin").await?;

    // Still on a legacy plan's price, with one seat: moved onto the plan's price, a seat per member
    let stripe = client::fake()
        .with(
            "api.stripe.com/v1/subscriptions/sub_1",
            client::sequence()
                .push(sub(1, "fleetlayer_team_monthly"))
                .push(sub(2, "fleetlayer_cloud_monthly"))
                .push(sub(2, "fleetlayer_cloud_monthly"))
                .push(sub(1, "fleetlayer_cloud_monthly")),
        )
        .with("api.stripe.com/*", anything());
    let body = |r: &client::Request| String::from_utf8_lossy(r.body()).into_owned();
    let posted = |r: &client::Request| r.method().as_str() == "POST" && r.url().ends_with("/v1/subscriptions/sub_1");
    assert_eq!(app::billing::seats::run(KEY).await?, Vec::<String>::new());
    stripe.assert_sent(|r| {
        posted(r)
            && body(r).contains("items%5B0%5D%5Bid%5D=si_plan")
            && body(r).contains("items%5B0%5D%5Bprice%5D=")
            && body(r).contains("items%5B0%5D%5Bquantity%5D=2")
            // Prorated onto the next invoice: nothing is charged when the members change (sc-11453)
            && body(r).contains("proration_behavior=create_prorations")
            && !body(r).contains("payment_behavior")
    });
    assert_eq!(seats(acme).await?, Some(2));
    assert!(!stripe.sent().iter().any(|r| r.url().contains("sub_staff")), "Staff is never billed");

    // Nothing changed: nothing to do
    let before = stripe.sent().len();
    app::billing::seats::run(KEY).await?;
    assert_eq!(stripe.sent().len(), before);

    // Someone leaves from a subscription that won't renew: there's no next invoice, so it's credited at once
    db::query!("UPDATE organizations SET cancel_at_period_end = true WHERE id = {acme}").update().await?;
    let reader_id = reader.id;
    db::query!("DELETE FROM memberships WHERE organization_id = {acme} AND user_id = {reader_id}").delete().await?;
    app::billing::seats::run(KEY).await?;
    stripe.assert_sent(|r| {
        posted(r)
            && body(r).contains("items%5B0%5D%5Bquantity%5D=1")
            && body(r).contains("proration_behavior=always_invoice")
    });
    assert_eq!(seats(acme).await?, Some(1));

    // DocSpring's staff, joining to help, aren't paid for
    let helper = user_in(acme, "helper@docspring.test", "member").await?;
    let helper_id = helper.id;
    db::query!("UPDATE users SET staff = true WHERE id = {helper_id}").update().await?;
    let before = stripe.sent().len();
    app::billing::seats::run(KEY).await?;
    assert_eq!(stripe.sent().len(), before, "the seats still match");
    Ok(())
}

#[laravel::test(app = with_stripe_key)]
async fn a_refused_change_fails_the_run(_app: Application) -> laravel::Result<()> {
    let acme = org("acme", "cloud", Some("sub_1")).await?;
    user_in(acme, "admin@example.com", "admin").await?;
    user_in(acme, "member@example.com", "member").await?;
    let _stripe = client::fake()
        .with(
            "api.stripe.com/v1/subscriptions/sub_1",
            client::sequence()
                .push(sub(1, "fleetlayer_cloud_monthly"))
                .push(client::response().status(400).json(json!({ "error": { "message": "no" } }))),
        )
        .with("api.stripe.com/*", anything());
    assert_eq!(app::billing::seats::run(KEY).await?, vec![acme.to_string()]);
    assert_eq!(seats(acme).await?, None, "still due next run");
    Ok(())
}

#[laravel::test]
async fn storage_is_pooled_per_person(app: Application) -> laravel::Result<()> {
    let acme = org("acme", "none", None).await?;
    let admin = user_in(acme, "admin@example.com", "admin").await?;
    user_in(acme, "member@example.com", "member").await?;
    user_in(acme, "reader@example.com", "read").await?;
    db::query!("UPDATE organizations SET trial_ends_at = now() + interval '3 days' WHERE id = {acme}").update().await?;
    app.get("/api/ui/orgs/acme")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_json_path("billing.people", 3)
        .assert_json_path("billing.storage.per_person_gb", 10)
        .assert_json_path("billing.storage.included_gb", 30)
        .assert_json_path("billing.storage.total_gb", 30);
    Ok(())
}

#[laravel::test(app = in_the_beta)]
async fn the_beta_gets_half_price_for_a_year(app: Application) -> laravel::Result<()> {
    let acme = org("acme", "none", None).await?;
    let admin = user_in(acme, "admin@example.com", "admin").await?;
    let stripe = client::fake().with("api.stripe.com/*", anything());
    app.get("/api/ui/billing/plans")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_json_path("beta.percent_off", 50.0)
        .assert_json_path("beta.months", 12);
    app.post("/api/ui/orgs/acme/billing/checkout")
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .json(json!({}))
        .await
        .assert_ok();
    let body = |r: &client::Request| String::from_utf8_lossy(r.body()).into_owned();
    stripe.assert_sent(|r| {
        r.url().ends_with("/v1/checkout/sessions") && body(r).contains("discounts%5B0%5D%5Bcoupon%5D=fleetlayer_beta")
    });
    Ok(())
}
