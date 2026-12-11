//! Hosted Fleetlayer's plan (sc-9503, sc-9579): signed webhook events only; a subscription sets the plan, its state
//! and renewal, and its end takes the plan away; an older event never undoes a newer one; Checkout keeps the trial and
//! takes a seat per member; the billing owner cancels renewal with the login alone; the price shows only signed in.

use app::billing::webhook::verify_signature;
use app::models::User;
use app::testing::fixtures::user_in;
use hmac::{Hmac, KeyInit, Mac};
use laravel::db;
use laravel::http::client;
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use sha2::Sha256;

const SECRET: &str = "whsec_test";

fn stripe() -> Application {
    app::testing::configure().with_env("FLEETLAYER_STRIPE_WEBHOOK_SECRET", SECRET).create()
}

fn signed(body: &str, t: i64) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(format!("{t}.{body}").as_bytes());
    format!("t={t},v1={}", hex::encode(mac.finalize().into_bytes()))
}

async fn org() -> laravel::Result<i64> {
    Ok(db::query!(
        "INSERT INTO organizations (pid, slug, name, created_at, updated_at) \
         VALUES (gen_random_uuid(), 'acme', 'Acme', now(), now()) RETURNING id"
    )
    .scalar()
    .await?
    .expect("an id"))
}

async fn post(app: &Application, mut event: serde_json::Value) -> TestResponse {
    // Test-mode events, unless the test says otherwise
    if event.get("livemode").is_none() {
        event["livemode"] = json!(false);
    }
    // In the API version billing reads, unless the test says otherwise
    if event.get("api_version").is_none() {
        event["api_version"] = json!(app::billing::stripe::API_VERSION);
    }
    let body = event.to_string();
    let now = laravel::now().timestamp().as_second();
    app.post("/webhooks/stripe")
        .header("stripe-signature", signed(&body, now))
        .header("content-type", "application/json")
        .body(body)
        .await
}

#[test]
fn signatures_are_checked_with_their_time() {
    let sig = signed("{}", 1_000);
    assert!(verify_signature(SECRET, &sig, b"{}", 1_100));
    assert!(!verify_signature(SECRET, &sig, b"{}", 1_000 + 301), "too old");
    assert!(!verify_signature(SECRET, &sig, b"{ }", 1_100), "another body");
    assert!(!verify_signature("whsec_other", &sig, b"{}", 1_100));
}

#[laravel::test(app = stripe)]
async fn an_unsigned_event_is_refused(app: Application) {
    app.post("/webhooks/stripe").header("stripe-signature", "t=1,v1=00").body("{}").await.assert_status(401);
}

/// Billing reads the pinned API version's shapes: an event from an endpoint made in another version (or in the
/// account's default) changes nothing, and Stripe sends it again once the endpoint is made again.
#[laravel::test(app = stripe)]
async fn an_event_in_another_api_version_is_refused(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    for version in [json!("2025-02-24.acacia"), json!(null)] {
        let mut event = subscription("created", org, "sub_1", "active", "cloud", 100);
        event["api_version"] = version;
        post(&app, event).await.assert_status(400);
    }
    let plan: Option<String> =
        db::query!("SELECT stripe_subscription_id FROM organizations WHERE id = {org}").scalar().await?.flatten();
    assert_eq!(plan, None, "nothing applied");
    Ok(())
}

type Row = (String, Option<String>, bool, Option<i64>, Option<String>, Option<String>);

async fn state(org: i64) -> laravel::Result<Row> {
    let row = db::query!(
        "SELECT plan, subscription_status, cancel_at_period_end, \
           extract(epoch FROM current_period_end)::bigint AS renews, stripe_subscription_id, billing_problem \
         FROM organizations WHERE id = {org}"
    )
    .select_one()
    .await?
    .expect("the organization");
    Ok((
        row.try_get("plan")?,
        row.try_get("subscription_status")?,
        row.try_get("cancel_at_period_end")?,
        row.try_get("renews")?,
        row.try_get("stripe_subscription_id")?,
        row.try_get("billing_problem")?,
    ))
}

fn checkout_completed(org: i64, sub: &str, plan: &str, created: i64) -> serde_json::Value {
    json!({ "type": "checkout.session.completed", "created": created, "data": { "object": {
        "mode": "subscription", "subscription": sub, "customer": "cus_1",
        "metadata": { "organization_id": org.to_string(), "plan": plan } } } })
}

fn subscription(kind: &str, org: i64, sub: &str, status: &str, plan: &str, created: i64) -> serde_json::Value {
    json!({ "type": format!("customer.subscription.{kind}"), "created": created, "data": { "object": {
        "id": sub, "customer": "cus_1", "status": status, "cancel_at_period_end": false,
        "metadata": { "organization_id": org.to_string() },
        "items": { "data": [ { "price": { "lookup_key": format!("fleetlayer_{plan}_monthly") },
                               "current_period_end": 1_900_000_000 } ] } } } })
}

#[laravel::test(app = stripe)]
async fn subscriptions_set_the_plan_and_older_events_change_nothing(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    user_in(org, "admin@example.com", "admin").await?;
    let meta = json!({ "organization_id": org.to_string() });
    // Checkout records the subscription and the plan, but not a status: that's the subscription's own events'
    post(&app, checkout_completed(org, "sub_1", "cloud", 100)).await.assert_ok();
    assert_eq!(state(org).await?, ("cloud".into(), None, false, None, Some("sub_1".into()), None));
    // The subscription's created event, older than Checkout's, still applies
    post(&app, subscription("created", org, "sub_1", "active", "cloud", 90)).await.assert_ok();
    assert_eq!(state(org).await?.1.as_deref(), Some("active"));

    // A change in the portal, still on a placeholder plan's price: that counts as the one plan, with its renewal and a
    // cancellation, and its seats are unknown until the seat sync moves it onto the plan's price
    post(
        &app,
        json!({ "type": "customer.subscription.updated", "created": 200, "data": { "object": {
        "id": "sub_1", "customer": "cus_1", "status": "active", "cancel_at_period_end": true, "metadata": meta,
        "items": { "data": [ { "quantity": 3, "price": { "lookup_key": "fleetlayer_company_monthly" },
                               "current_period_end": 1_900_000_000 } ] } } } }),
    )
    .await
    .assert_ok();
    assert_eq!(
        state(org).await?,
        ("cloud".into(), Some("active".into()), true, Some(1_900_000_000), Some("sub_1".into()), None)
    );
    let seats: Option<i32> = db::query!("SELECT seats FROM organizations WHERE id = {org}").scalar().await?.flatten();
    assert_eq!(seats, None, "a legacy price's quantity isn't the plan's seats");

    post(&app, subscription("updated", org, "sub_1", "past_due", "cloud", 250)).await.assert_ok();
    let problem = state(org).await?.5;
    assert!(problem.is_some_and(|p| p.contains("payment failed")), "past due shows a problem");

    post(
        &app,
        json!({ "type": "customer.subscription.deleted", "created": 300, "data": { "object": {
        "id": "sub_1", "customer": "cus_1" } } }),
    )
    .await
    .assert_ok();
    assert_eq!(state(org).await?, ("none".into(), Some("canceled".into()), false, None, Some("sub_1".into()), None));
    let kinds = || async {
        db::query!("SELECT string_agg(kind, ',' ORDER BY id) FROM emails").scalar::<Option<String>>().await
    };
    assert_eq!(
        kinds().await?.flatten().as_deref(),
        Some("subscription_ended"),
        "its end is its own email, not a plan change to \"No plan\""
    );
    // A late "active", from before the cancellation or the same second, can't bring it back
    for created in [200, 300] {
        post(&app, subscription("updated", org, "sub_1", "active", "cloud", created))
            .await
            .assert_ok()
            .assert_json_path("ignored", "an ended subscription");
    }
    assert_eq!(state(org).await?.0, "none");

    // Subscribing again starts afresh, whichever event comes first
    post(&app, checkout_completed(org, "sub_2", "cloud", 500)).await.assert_ok();
    assert_eq!(state(org).await?, ("cloud".into(), None, false, None, Some("sub_2".into()), None));
    post(&app, subscription("created", org, "sub_2", "active", "cloud", 490)).await.assert_ok();
    assert_eq!(state(org).await?.1.as_deref(), Some("active"));
    Ok(())
}

#[laravel::test(app = stripe_test_key)]
async fn a_second_subscription_shows_until_one_is_cancelled(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    post(&app, subscription("created", org, "sub_a", "active", "cloud", 100)).await.assert_ok();
    // A second one, live: a notice, and it's not the one tracked
    post(&app, subscription("created", org, "sub_b", "active", "cloud", 110))
        .await
        .assert_ok()
        .assert_json_path("ignored", "another subscription");
    let row = state(org).await?;
    assert_eq!((row.0.as_str(), row.4.as_deref()), ("cloud", Some("sub_a")));
    assert!(row.5.as_deref().is_some_and(|p| p.contains("two subscriptions")));
    // Cancelling the second clears it
    post(
        &app,
        json!({ "type": "customer.subscription.deleted", "created": 120, "data": { "object": {
        "id": "sub_b", "customer": "cus_1", "status": "canceled" } } }),
    )
    .await
    .assert_ok();
    assert_eq!(state(org).await?.5, None);
    // Again, and this time the tracked one is cancelled: the other is adopted from Stripe
    post(&app, subscription("updated", org, "sub_c", "active", "cloud", 130)).await.assert_ok();
    let listed = json!({ "data": [
        { "id": "sub_a", "status": "canceled" },
        { "id": "sub_c", "customer": "cus_1", "status": "active",
          "items": { "data": [ { "price": { "lookup_key": "fleetlayer_cloud_monthly" },
                                 "current_period_end": 1_900_000_000 } ] } } ] });
    let stripe = client::fake().with("api.stripe.com/v1/subscriptions*", listed);
    post(
        &app,
        json!({ "type": "customer.subscription.deleted", "created": 140, "data": { "object": {
        "id": "sub_a", "customer": "cus_1", "status": "canceled" } } }),
    )
    .await
    .assert_ok();
    stripe.assert_sent(|r| r.url().contains("/v1/subscriptions?") && r.url().contains("customer=cus_1"));
    assert_eq!(
        state(org).await?,
        ("cloud".into(), Some("active".into()), false, Some(1_900_000_000), Some("sub_c".into()), None)
    );
    Ok(())
}

#[laravel::test]
async fn an_unpaid_subscription_lapses(app: Application) -> laravel::Result<()> {
    use app::billing::{Standing, standing};
    let org = org().await?;
    db::query!(
        "UPDATE organizations SET stripe_subscription_id = 'sub_1', subscription_status = 'unpaid', \
           trial_ends_at = now() - interval '1 day' WHERE id = {org}"
    )
    .update()
    .await?;
    let now = laravel::now().timestamp();
    let mut o = app::models::Organization::find_or_fail(org).await?;
    assert_eq!(standing(&o, now), Standing::Lapsed, "Stripe gave up retrying");
    o.subscription_status = Some("past_due".into());
    assert_eq!(standing(&o, now), Standing::PastDue);
    // Past due counts as paid up for FLEETLAYER_PAST_DUE_DAYS (14) from the first failure (sc-10760)
    o.payment_failing_since = Some(now - laravel::time::SignedDuration::from_hours(24 * 13));
    assert_eq!(standing(&o, now), Standing::PastDue);
    // The pages say by when: a day from now
    let by = app::billing::summary(&o).await?["payment_due_by"].as_str().map(str::to_string);
    let expected = (now + laravel::time::SignedDuration::from_hours(24)).strftime("%Y-%m-%d").to_string();
    assert!(by.as_deref().is_some_and(|b| b.starts_with(&expected)), "{by:?}");
    o.payment_failing_since = Some(now - laravel::time::SignedDuration::from_hours(24 * 14));
    assert_eq!(standing(&o, now), Standing::Lapsed, "failing for two weeks");
    assert_eq!(app::billing::summary(&o).await?["payment_due_by"], serde_json::Value::Null, "only while it counts");
    o.payment_failing_since = None;
    o.subscription_status = Some("incomplete".into());
    assert_eq!(standing(&o, now), Standing::Lapsed, "never paid");
    let _ = app;
    Ok(())
}

#[laravel::test(app = stripe)]
async fn stripe_giving_up_on_a_payment_emails_once(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    user_in(org, "admin@example.com", "admin").await?;
    let stopped =
        || async { db::query!("SELECT count(*) FROM emails WHERE kind = 'payment_stopped'").scalar::<i64>().await };
    post(&app, subscription("created", org, "sub_1", "active", "cloud", 100)).await.assert_ok();
    post(&app, subscription("updated", org, "sub_1", "past_due", "cloud", 200)).await.assert_ok();
    assert_eq!(stopped().await?, Some(0), "Stripe still retries, and emails the failure itself");
    let since = || async {
        db::query!("SELECT payment_failing_since FROM organizations WHERE id = {org}")
            .scalar::<Option<laravel::time::Timestamp>>()
            .await
            .map(Option::flatten)
    };
    let first = since().await?.expect("the first failure is recorded");
    post(&app, subscription("updated", org, "sub_1", "unpaid", "cloud", 300)).await.assert_ok();
    assert_eq!(stopped().await?, Some(1), "Stripe gave up: we say so");
    // Stripe retries its events, and sends another update for the same unpaid subscription
    post(&app, subscription("updated", org, "sub_1", "unpaid", "cloud", 300)).await.assert_ok();
    post(&app, subscription("updated", org, "sub_1", "unpaid", "cloud", 400)).await.assert_ok();
    assert_eq!(stopped().await?, Some(1), "once per subscription");
    assert_eq!(since().await?, Some(first), "counted from the first failure, not the latest");
    post(&app, subscription("updated", org, "sub_1", "active", "cloud", 500)).await.assert_ok();
    assert_eq!(since().await?, None, "paid: over");
    let recipient: Option<String> =
        db::query!("SELECT recipient FROM emails WHERE kind = 'payment_stopped'").scalar().await?;
    assert_eq!(recipient.as_deref(), Some("admin@example.com"), "to the billing contact");
    Ok(())
}

fn with_stripe_key() -> Application {
    app::testing::configure()
        .with_envs([
            ("FLEETLAYER_STRIPE_SECRET_KEY", "sk_test_x"),
            ("FLEETLAYER_APP_URL", "https://app.fleetlayer.test"),
        ])
        .create()
}

#[laravel::test(app = with_stripe_key)]
async fn admins_and_the_billing_owner_check_out_keeping_the_trial(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    let admin = user_in(org, "admin@example.com", "admin").await?;
    let reader = user_in(org, "reader@example.com", "member").await?;
    let outsider =
        create!(User { pid: laravel::str::uuid7(), name: "Out", email: "out@example.com", staff: false }).await?;
    // Every Stripe call answers with an object that has an ID, a URL and an empty list
    let stripe = client::fake()
        .with("api.stripe.com/*", json!({ "id": "cs_1", "url": "https://checkout.stripe.test/cs_1", "data": [], "percent_off": 50.0, "duration": "repeating", "duration_in_months": 12, "valid": true, "applies_to": { "products": ["fleetlayer_cloud"] } }));
    app.get("/api/ui/billing/plans")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_json_path("stripe_enabled", true)
        .assert_json_path("trial_days", 14)
        .assert_json_path("plans.0.id", "cloud")
        .assert_json_path("plans.0.price_cents", 2_000)
        .assert_json_path("beta", serde_json::Value::Null);
    assert_eq!(
        app.get("/api/ui/billing/plans").acting_as(&admin).await.json()["plans"].as_array().map(Vec::len),
        Some(1)
    );
    let checkout = |user: &User| {
        app.post("/api/ui/orgs/acme/billing/checkout")
            .acting_as(user)
            .header("sec-fetch-site", "same-origin")
            .json(json!({}))
    };
    checkout(&outsider).await.assert_status(404);
    checkout(&reader).await.assert_status(403);
    checkout(&admin).await.assert_ok().assert_json_path("url", "https://checkout.stripe.test/cs_1");
    let customer: Option<String> = db::query!("SELECT stripe_customer_id FROM organizations WHERE id = {org}")
        .scalar::<Option<String>>()
        .await?
        .flatten();
    assert_eq!(customer.as_deref(), Some("cs_1"), "the Stripe customer is kept on the organization");
    let session = |r: &laravel::http::client::Request| r.url().ends_with("/v1/checkout/sessions");
    let body = |r: &laravel::http::client::Request| String::from_utf8_lossy(r.body()).into_owned();
    stripe.assert_sent(|r| session(r) && body(r).contains("trial_end"));
    // A seat per member, the read-only one too; sign-ups are open here, so no beta coupon
    stripe.assert_sent(|r| session(r) && body(r).contains("line_items%5B0%5D%5Bquantity%5D=2"));
    stripe.assert_sent(|r| session(r) && !body(r).contains("discounts"));
    // The billing owner checks out too, whatever their role; with the trial nearly over, it's charged at once.
    let reader_id = reader.id;
    db::query!(
        "UPDATE organizations SET billing_owner_id = {reader_id}, trial_ends_at = now() + interval '1 day' \
         WHERE id = {org}"
    )
    .update()
    .await?;
    let before = stripe.sent().len();
    checkout(&reader).await.assert_ok();
    let sent = stripe.sent();
    let last = sent[before..].iter().rfind(|r| session(r)).expect("a Checkout session");
    assert!(!body(last).contains("trial_end"), "two days or less of trial left: no trial on the subscription");
    Ok(())
}

fn with_live_key() -> Application {
    app::testing::configure()
        .with_envs([
            ("FLEETLAYER_STRIPE_SECRET_KEY", "rk_live_x"),
            ("FLEETLAYER_APP_URL", "https://app.fleetlayer.test"),
        ])
        .create()
}

#[laravel::test(app = with_live_key)]
async fn the_decided_price_shows_with_a_live_key_to_people_signed_in(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    let admin = user_in(org, "admin@example.com", "admin").await?;
    app.get("/api/ui/billing/plans").header("accept", "application/json").await.assert_status(401);
    app.get("/api/ui/billing/plans")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_json_path("stripe_enabled", true)
        .assert_json_path("prices_decided", true)
        .assert_json_path("plans.0.price_cents", 2_000)
        .assert_json_path("plans.0.storage_gb", 10)
        .assert_json_path("storage_pack.price_cents", 500);
    Ok(())
}

#[laravel::test(app = with_stripe_key)]
async fn the_billing_owner_cancels_renewal_with_the_login_alone(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    let _admin = user_in(org, "admin@example.com", "admin").await?;
    let owner = user_in(org, "owner@example.com", "read").await?;
    let other = user_in(org, "other@example.com", "member").await?;
    let owner_id = owner.id;
    db::query!(
        "UPDATE organizations SET billing_owner_id = {owner_id}, stripe_subscription_id = 'sub_1', \
           stripe_customer_id = 'cus_1', subscription_status = 'active', plan = 'cloud' WHERE id = {org}"
    )
    .update()
    .await?;
    // A seat change waits for the next invoice, which a cancelled subscription won't have: it's invoiced first
    let stripe = client::fake()
        .with(
            "api.stripe.com/v1/subscriptions/sub_1",
            client::sequence()
                .push(json!({ "id": "sub_1", "cancel_at_period_end": true }))
                .push(json!({ "id": "sub_1", "cancel_at_period_end": false })),
        )
        .with("api.stripe.com/v1/invoiceitems*", json!({ "data": [ { "id": "ii_1" } ] }))
        .with("api.stripe.com/v1/invoices", json!({ "id": "in_1" }));
    let call = |user: &User, what: &str| {
        app.post(format!("/api/ui/orgs/acme/billing/{what}")).acting_as(user).header("sec-fetch-site", "same-origin")
    };
    call(&other, "cancel").await.assert_status(403);
    stripe.assert_nothing_sent();
    call(&owner, "cancel").await.assert_ok().assert_json_path("cancel_at_period_end", true);
    stripe.assert_sent(|r| {
        r.url().ends_with("/v1/subscriptions/sub_1") && String::from_utf8_lossy(r.body()) == "cancel_at_period_end=true"
    });
    stripe.assert_sent(|r| {
        let body = String::from_utf8_lossy(r.body()).into_owned();
        r.url().ends_with("/v1/invoices")
            && body.contains("subscription=sub_1")
            && body.contains("pending_invoice_items_behavior=include")
    });
    let cancelling: Option<bool> =
        db::query!("SELECT cancel_at_period_end FROM organizations WHERE id = {org}").scalar().await?;
    assert_eq!(cancelling, Some(true));
    let standing =
        app::billing::standing(&app::models::Organization::find_or_fail(org).await?, laravel::now().timestamp());
    assert_eq!(standing, app::billing::Standing::Active, "it runs to the end of the period");
    call(&owner, "resume").await.assert_ok().assert_json_path("cancel_at_period_end", false);
    Ok(())
}

#[laravel::test]
async fn a_trial_is_the_persons_and_then_the_organization_lapses(app: Application) -> laravel::Result<()> {
    use app::billing::{Standing, standing};
    let now = laravel::now().timestamp();
    let ada = create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: false }).await?;
    let ada_id = ada.id;
    db::query!("UPDATE users SET created_at = now() - interval '20 days' WHERE id = {ada_id}").update().await?;
    let made = app::auth::orgs::create_org(&ada, "late", "Late").await?;
    let org = app::models::Organization::query()
        .filter(app::models::Organization::slug.eq(made.as_str()))
        .first()
        .await?
        .expect("the organization");
    assert_eq!(standing(&org, now), Standing::Lapsed, "a new organization doesn't make a new trial");
    assert!(!standing(&org, now).in_good_standing());

    let grace =
        create!(User { pid: laravel::str::uuid7(), name: "Grace", email: "grace@example.com", staff: false }).await?;
    let made = app::auth::orgs::create_org(&grace, "fresh", "Fresh").await?;
    let mut org = app::models::Organization::query()
        .filter(app::models::Organization::slug.eq(made.as_str()))
        .first()
        .await?
        .expect("the organization");
    assert_eq!(standing(&org, now), Standing::Trial);
    let days = (org.trial_ends_at.as_second() - now.as_second()) / 86_400;
    assert!((13..=14).contains(&days), "14 days from sign-up, give or take the seconds: {days}");
    org.subscription_status = Some("past_due".into());
    org.stripe_subscription_id = Some("sub_1".into());
    assert_eq!(standing(&org, now), Standing::PastDue);
    org.plan = "staff".into();
    assert_eq!(standing(&org, now), Standing::Staff);
    let _ = app;
    Ok(())
}

fn stripe_settings(key: Option<&str>, api_url: Option<&str>) -> app::config::Stripe {
    app::config::Stripe {
        secret_key: key.map(str::to_string),
        webhook_secret: Some("whsec_x".into()),
        past_due_days: 14,
        api_url: api_url.map(str::to_string),
    }
}

#[test]
fn production_never_runs_on_a_test_key() {
    use laravel::config::app::Environment::{Local, Production};
    let stripe = |key: &str| stripe_settings(Some(key), None);
    assert!(app::billing::check(&stripe("sk_test_x"), &Production).is_err());
    assert!(app::billing::check(&stripe("rk_test_x"), &Production).is_err());
    assert!(app::billing::check(&stripe("rk_live_x"), &Production).is_ok());
    assert!(app::billing::check(&stripe("sk_test_x"), &Local).is_ok());
    // Unset, production doesn't start at all (tests/hosts.rs): there's no key to check
    assert!(app::billing::check(&stripe_settings(None, None), &Local).is_ok());
}

/// The end-to-end tests' stand-in for Stripe (`FLEETLAYER_STRIPE_API_URL`) runs only in development with a test key:
/// anywhere else, or beside a live key, the app won't boot, and calls go to Stripe whatever the setting says.
#[test]
fn the_stripe_stand_in_is_for_development_with_a_test_key_only() {
    use laravel::config::app::Environment::{Local, Other, Production, Staging, Testing};
    let fake = Some(" http://127.0.0.1:5161/stripe/v1/ ");
    let test_key = stripe_settings(Some("sk_test_x"), fake);
    assert_eq!(test_key.api(&Local), "http://127.0.0.1:5161/stripe/v1");
    assert_eq!(test_key.api(&Testing), "http://127.0.0.1:5161/stripe/v1");
    assert!(app::billing::check(&test_key, &Local).is_ok());
    for env in [Production, Staging, Other("preview".into())] {
        assert_eq!(test_key.api(&env), app::billing::API, "{env:?}");
        let refused = app::billing::check(&test_key, &env).expect_err("not outside development");
        assert!(refused.to_string().contains("FLEETLAYER_STRIPE_API_URL"), "{refused}");
    }
    // A live key never goes to a stand-in, even in development
    for live in ["sk_live_x", "rk_live_x"] {
        let settings = stripe_settings(Some(live), fake);
        assert_eq!(settings.api(&Local), app::billing::API);
        let refused = app::billing::check(&settings, &Local).expect_err("not with a live key");
        assert!(refused.to_string().contains("live Stripe key"), "{refused}");
    }
    // Empty is unset
    assert_eq!(stripe_settings(Some("sk_test_x"), Some("  ")).api(&Local), app::billing::API);
    assert!(app::billing::check(&stripe_settings(Some("rk_live_x"), Some("")), &Production).is_ok());
}

fn stripe_test_key() -> Application {
    app::testing::configure()
        .with_envs([("FLEETLAYER_STRIPE_WEBHOOK_SECRET", SECRET), ("FLEETLAYER_STRIPE_SECRET_KEY", "sk_test_x")])
        .create()
}

#[laravel::test(app = stripe_test_key)]
async fn an_event_from_the_other_mode_is_refused(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    let event = |livemode: bool| {
        json!({
            "type": "customer.subscription.deleted", "created": 1_800_000_000, "livemode": livemode,
            "data": { "object": { "id": "sub_1", "metadata": { "organization_id": org.to_string() } } },
        })
    };
    post(&app, event(true)).await.assert_status(400);
    post(&app, event(false)).await.assert_ok();
    Ok(())
}

#[laravel::test(app = stripe)]
async fn a_paid_invoice_keeps_the_two_subscriptions_notice(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    let notice = "This organization has two subscriptions. Cancel one in Manage billing.";
    db::query!("UPDATE organizations SET billing_problem = {notice} WHERE id = {org}").update().await?;
    let paid = json!({
        "type": "invoice.paid", "created": 1_800_000_000,
        "data": { "object": { "id": "in_1", "metadata": { "organization_id": org.to_string() } } },
    });
    post(&app, paid.clone()).await.assert_ok();
    let problem: Option<String> = db::query!("SELECT billing_problem FROM organizations WHERE id = {org}")
        .scalar::<Option<String>>()
        .await?
        .flatten();
    assert_eq!(problem.as_deref(), Some(notice));
    let failed = "Payment for INV-1 failed.";
    db::query!("UPDATE organizations SET billing_problem = {failed} WHERE id = {org}").update().await?;
    post(&app, paid).await.assert_ok();
    let problem: Option<String> = db::query!("SELECT billing_problem FROM organizations WHERE id = {org}")
        .scalar::<Option<String>>()
        .await?
        .flatten();
    assert_eq!(problem, None);
    Ok(())
}

fn sub(packs: Option<i64>) -> serde_json::Value {
    let mut items =
        vec![json!({ "id": "si_plan", "quantity": 1, "price": { "lookup_key": "fleetlayer_cloud_monthly" } })];
    if let Some(n) = packs {
        items.push(
            json!({ "id": "si_storage", "quantity": n, "price": { "lookup_key": "fleetlayer_storage_monthly" } }),
        );
    }
    json!({ "id": "sub_1", "items": { "data": items } })
}

#[laravel::test(app = with_stripe_key)]
async fn storage_packs_change_the_subscription(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    let admin = user_in(org, "admin@example.com", "admin").await?;
    db::query!(
        "UPDATE organizations SET stripe_subscription_id = 'sub_1', stripe_customer_id = 'cus_1', \
           subscription_status = 'active', plan = 'cloud' WHERE id = {org}"
    )
    .update()
    .await?;
    // Each change reads the subscription, then updates it; Stripe's answer is the count we keep
    let stripe = client::fake()
        .with(
            "api.stripe.com/v1/subscriptions/sub_1",
            client::sequence()
                .push(sub(None))
                .push(sub(Some(3)))
                .push(sub(Some(3)))
                .push(sub(Some(5)))
                .push(sub(Some(5)))
                .push(sub(None))
                .push(sub(None))
                .push(sub(None))
                .push(sub(None)),
        )
        .with("api.stripe.com/*", json!({ "id": "price_x", "url": "https://x.test", "data": [], "percent_off": 50.0, "duration": "repeating", "duration_in_months": 12, "valid": true, "applies_to": { "products": ["fleetlayer_cloud"] } }));
    let body = |r: &laravel::http::client::Request| String::from_utf8_lossy(r.body()).into_owned();
    let posted = |r: &laravel::http::client::Request| {
        r.method().as_str() == "POST" && r.url().ends_with("/v1/subscriptions/sub_1")
    };
    let packs = async || -> laravel::Result<i32> {
        Ok(db::query!("SELECT storage_packs FROM organizations WHERE id = {org}").scalar().await?.unwrap_or(-1))
    };
    let put = |path: &str, v: serde_json::Value| {
        app.put(format!("/api/ui/orgs/acme/billing/{path}"))
            .acting_as(&admin)
            .header("sec-fetch-site", "same-origin")
            .json(v)
    };
    put("storage", json!({ "packs": 41 })).await.assert_status(400);

    // Added: a new item, paid at once or not at all
    put("storage", json!({ "packs": 3 })).await.assert_ok().assert_json_path("packs", 3);
    stripe.assert_sent(|r| {
        posted(r)
            && body(r).contains("items%5B0%5D%5Bquantity%5D=3")
            && !body(r).contains("items%5B0%5D%5Bid%5D")
            && body(r).contains("proration_behavior=always_invoice")
            && body(r).contains("payment_behavior=error_if_incomplete")
    });
    assert_eq!(packs().await?, 3);
    // Each person brings 10 GB (one here), plus the packs
    app.get("/api/ui/orgs/acme").acting_as(&admin).await.assert_json_path("billing.storage.total_gb", 10 + 3 * 50);

    // More: the same item's quantity
    put("storage", json!({ "packs": 5 })).await.assert_ok().assert_json_path("packs", 5);
    stripe.assert_sent(|r| {
        posted(r)
            && body(r).contains("items%5B0%5D%5Bid%5D=si_storage")
            && body(r).contains("items%5B0%5D%5Bquantity%5D=5")
            && body(r).contains("payment_behavior=error_if_incomplete")
    });
    assert_eq!(packs().await?, 5);

    // None: the item goes, credited
    put("storage", json!({ "packs": 0 })).await.assert_ok().assert_json_path("packs", 0);
    stripe.assert_sent(|r| {
        posted(r)
            && body(r).contains("items%5B0%5D%5Bid%5D=si_storage")
            && body(r).contains("items%5B0%5D%5Bdeleted%5D=true")
            && !body(r).contains("payment_behavior")
    });
    assert_eq!(packs().await?, 0);

    // A failed payment: nothing more is added until the card is fixed
    db::query!("UPDATE organizations SET subscription_status = 'past_due' WHERE id = {org}").update().await?;
    let sent = stripe.sent().len();
    put("storage", json!({ "packs": 1 })).await.assert_status(402);
    assert_eq!(stripe.sent().len(), sent + 1, "only the subscription read for the storage change");

    // Without a live subscription there's nothing to change
    db::query!("UPDATE organizations SET subscription_status = 'canceled' WHERE id = {org}").update().await?;
    put("storage", json!({ "packs": 1 })).await.assert_status(400);
    Ok(())
}

#[laravel::test(app = with_stripe_key)]
async fn a_declined_card_changes_nothing(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    let admin = user_in(org, "admin@example.com", "admin").await?;
    db::query!(
        "UPDATE organizations SET stripe_subscription_id = 'sub_1', subscription_status = 'active', plan = 'cloud' \
         WHERE id = {org}"
    )
    .update()
    .await?;
    let _stripe = client::fake()
        .with(
            "api.stripe.com/v1/subscriptions/sub_1",
            client::sequence().push(sub(None)).push(
                client::response()
                    .status(402)
                    .json(json!({ "error": { "type": "card_error", "message": "Your card was declined." } })),
            ),
        )
        .with("api.stripe.com/*", json!({ "id": "price_x", "data": [], "percent_off": 50.0, "duration": "repeating", "duration_in_months": 12, "valid": true, "applies_to": { "products": ["fleetlayer_cloud"] } }));
    let response = app
        .put("/api/ui/orgs/acme/billing/storage")
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "packs": 2 }))
        .await;
    response.assert_status(402);
    assert!(response.text().contains("Your card was declined. Nothing was changed"), "{}", response.text());
    let packs: Option<i32> = db::query!("SELECT storage_packs FROM organizations WHERE id = {org}").scalar().await?;
    assert_eq!(packs, Some(0));
    Ok(())
}

#[laravel::test(app = stripe)]
async fn the_webhook_reads_the_storage_packs(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    post(
        &app,
        json!({ "type": "customer.subscription.updated", "created": 100, "data": { "object": {
        "id": "sub_1", "customer": "cus_1", "status": "active", "metadata": { "organization_id": org.to_string() },
        "discounts": [ { "object": "discount", "source": { "type": "coupon",
            "coupon": { "id": "fleetlayer_beta", "percent_off": 50.0 } }, "end": 1_930_000_000 } ],
        "items": { "data": [
            { "quantity": 2, "price": { "lookup_key": "fleetlayer_storage_monthly" } },
            { "quantity": 1, "price": { "lookup_key": "fleetlayer_cloud_monthly" }, "current_period_end": 1_900_000_000 }
        ] } } } }),
    )
    .await
    .assert_ok();
    let row = db::query!(
        "SELECT plan, storage_packs, extract(epoch FROM current_period_end)::bigint AS renews \
         FROM organizations WHERE id = {org}"
    )
    .select_one()
    .await?
    .expect("the organization");
    assert_eq!(row.try_get::<String>("plan")?, "cloud", "the plan's item, wherever it is");
    assert_eq!(row.try_get::<i32>("storage_packs")?, 2);
    assert_eq!(row.try_get::<Option<i64>>("renews")?, Some(1_900_000_000));
    let discount = db::query!(
        "SELECT discount_percent, extract(epoch FROM discount_ends_at)::bigint AS ends FROM organizations \
         WHERE id = {org}"
    )
    .select_one()
    .await?
    .expect("the organization");
    assert_eq!(discount.try_get::<Option<f64>>("discount_percent")?, Some(50.0), "the beta's coupon");
    assert_eq!(discount.try_get::<Option<i64>>("ends")?, Some(1_930_000_000));

    // The storage item removed: none
    post(
        &app,
        json!({ "type": "customer.subscription.updated", "created": 200, "data": { "object": {
        "id": "sub_1", "customer": "cus_1", "status": "active", "metadata": { "organization_id": org.to_string() },
        "items": { "data": [ { "quantity": 1, "price": { "lookup_key": "fleetlayer_cloud_monthly" } } ] } } } }),
    )
    .await
    .assert_ok();
    let packs: Option<i32> = db::query!("SELECT storage_packs FROM organizations WHERE id = {org}").scalar().await?;
    assert_eq!(packs, Some(0));
    let discount: Option<f64> =
        db::query!("SELECT discount_percent FROM organizations WHERE id = {org}").scalar().await?.flatten();
    assert_eq!(discount, None, "the discount is gone with it");
    Ok(())
}

/// sc-10760: the webhook takes only what this server's own Checkout would make. An event whose customer isn't the
/// organization's, a subscription without a Fleetlayer plan's price, and Staff named in metadata change nothing.
#[laravel::test(app = stripe)]
async fn the_webhook_takes_only_fleetlayer_subscriptions_of_the_organizations_customer(
    app: Application,
) -> laravel::Result<()> {
    let org = org().await?;
    post(&app, checkout_completed(org, "sub_1", "staff", 100)).await.assert_ok();
    assert_ne!(state(org).await?.0, "staff", "Stripe never makes an organization Staff");
    post(&app, subscription("created", org, "sub_1", "active", "cloud", 110)).await.assert_ok();
    assert_eq!(state(org).await?.0, "cloud");

    // Another customer's subscription naming this organization in its metadata
    let mut other = subscription("updated", org, "sub_1", "active", "cloud", 120);
    other["data"]["object"]["customer"] = json!("cus_evil");
    post(&app, other).await.assert_ok().assert_json_path("ignored", "not a Fleetlayer organization's");
    assert_eq!(state(org).await?.0, "cloud");

    // A subscription to something else on the same customer
    let mut foreign = subscription("updated", org, "sub_1", "active", "cloud", 130);
    foreign["data"]["object"]["items"]["data"][0]["price"]["lookup_key"] = json!("something_else");
    foreign["data"]["object"]["metadata"]["plan"] = json!("cloud");
    post(&app, foreign).await.assert_ok().assert_json_path("ignored", "not a Fleetlayer plan's subscription");
    assert_eq!(state(org).await?.0, "cloud");
    Ok(())
}

fn stripe_and_key() -> Application {
    app::testing::configure()
        .with_env("FLEETLAYER_STRIPE_WEBHOOK_SECRET", SECRET)
        .with_env("FLEETLAYER_STRIPE_SECRET_KEY", "sk_test_x")
        .create()
}

/// sc-10828: a subscription whose organization was deleted (a Checkout that finished after the delete) is cancelled
/// at once and its first payment refunded, never billed monthly to someone with no organization.
#[laravel::test(app = stripe_and_key)]
async fn a_subscription_for_a_deleted_organization_is_cancelled_and_refunded(app: Application) -> laravel::Result<()> {
    let gone = org().await?;
    db::query!("DELETE FROM organizations WHERE id = {gone}").delete().await?;
    let stripe = client::fake()
        .with(
            "api.stripe.com/v1/subscriptions/sub_9*",
            client::sequence()
                .push(json!({ "id": "sub_9", "customer": "cus_1", "status": "active", "items": ours(),
                    "latest_invoice": { "id": "in_9", "amount_paid": 2000, "payments": { "data": [ { "payment": { "type": "payment_intent", "payment_intent": "pi_9" } } ] } } }))
                .push(json!({ "id": "sub_9", "status": "canceled" }))
                .push(json!({ "id": "sub_9", "customer": "cus_1", "status": "canceled", "items": ours(),
                    "latest_invoice": { "id": "in_9", "amount_paid": 2000, "payments": { "data": [ { "payment": { "type": "payment_intent", "payment_intent": "pi_9" } } ] } } })),
        )
        .with(
            "api.stripe.com/v1/subscriptions/sub_other*",
            json!({ "id": "sub_other", "customer": "cus_2", "status": "active",
                "items": { "data": [ { "price": { "lookup_key": "another_product_monthly" } } ] },
                "latest_invoice": { "id": "in_o", "amount_paid": 500, "payments": { "data": [ { "payment": { "type": "payment_intent", "payment_intent": "pi_o" } } ] } } }),
        )
        .with(
            "api.stripe.com/v1/refunds*",
            client::sequence()
                .push(json!({ "data": [] }))
                .push(json!({ "id": "re_9" }))
                .push(json!({ "data": [ { "id": "re_9" } ] })),
        );
    post(&app, checkout_completed(gone, "sub_9", "cloud", 100))
        .await
        .assert_ok()
        .assert_json_path("cancelled", "its organization was deleted");
    stripe.assert_sent(|r| r.method().as_str() == "DELETE" && r.url().ends_with("/v1/subscriptions/sub_9"));
    stripe.assert_sent(|r| {
        r.method().as_str() == "POST"
            && r.url().ends_with("/v1/refunds")
            && String::from_utf8_lossy(r.body()).contains("payment_intent=pi_9")
            && r.header("idempotency-key") == Some("orphan-refund-pi_9")
    });
    // Its subscription event too: cancelled already, and the refund is found rather than asked again
    post(&app, subscription("created", gone, "sub_9", "active", "cloud", 101)).await.assert_ok();
    let sent = |method: &str, path: &str| {
        stripe.sent().iter().filter(|r| r.method().as_str() == method && r.url().ends_with(path)).count()
    };
    assert_eq!(sent("DELETE", "/v1/subscriptions/sub_9"), 1, "cancelled once");
    assert_eq!(sent("POST", "/v1/refunds"), 1, "refunded once");
    // The invoice's payments, which Stripe returns only when asked, name the intent refunded; every call asks for the
    // pinned API version
    stripe.assert_sent(|r| {
        let url = r.url();
        r.method().as_str() == "GET"
            && (url.contains("expand%5B%5D=latest_invoice.payments")
                || url.contains("expand[]=latest_invoice.payments"))
    });
    assert!(
        stripe.sent().iter().all(|r| r.header("stripe-version") == Some(app::billing::stripe::API_VERSION)),
        "every call pins the API version"
    );
    // Another product's subscription, on a shared Stripe account, is left alone
    post(&app, checkout_completed(gone, "sub_other", "cloud", 102)).await.assert_ok();
    assert_eq!(sent("DELETE", "/v1/subscriptions/sub_other"), 0);
    assert_eq!(sent("POST", "/v1/refunds"), 1, "nothing refunded for it");
    Ok(())
}

fn ours() -> serde_json::Value {
    json!({ "data": [ { "price": { "lookup_key": "fleetlayer_cloud_monthly" } } ] })
}

/// A subscription its organization's delete ended carries a comment, so its late events refund nothing.
#[laravel::test(app = stripe_and_key)]
async fn a_subscription_ended_with_its_organization_is_not_refunded(app: Application) -> laravel::Result<()> {
    let gone = org().await?;
    db::query!("DELETE FROM organizations WHERE id = {gone}").delete().await?;
    let stripe = client::fake().with(
        "api.stripe.com/v1/subscriptions/sub_8*",
        json!({ "id": "sub_8", "customer": "cus_1", "status": "canceled", "items": ours(),
            "cancellation_details": { "comment": app::billing::orphans::DELETED_WITH_ORG },
            "latest_invoice": { "id": "in_8", "amount_paid": 2000, "payments": { "data": [ { "payment": { "type": "payment_intent", "payment_intent": "pi_8" } } ] } } }),
    );
    post(&app, subscription("deleted", gone, "sub_8", "canceled", "cloud", 200)).await.assert_ok();
    assert!(!stripe.sent().iter().any(|r| r.url().contains("/v1/refunds")), "nothing refunded");
    Ok(())
}

/// `stripe:setup`'s check: the endpoints that send to the app, and whether each sends the pinned API version. One
/// made without a version (the account's default) or in another counts as wrong.
#[laravel::test(app = stripe_and_key)]
async fn the_apps_webhook_endpoints_and_their_versions(_app: Application) -> laravel::Result<()> {
    use app::billing::stripe::{API_VERSION, app_endpoints};
    let stripe = client::fake().with(
        "api.stripe.com/v1/webhook_endpoints*",
        json!({ "data": [
            { "id": "we_1", "url": "https://api.example.test/webhooks/stripe", "api_version": API_VERSION },
            { "id": "we_2", "url": "https://api.example.test/webhooks/stripe/", "api_version": null },
            { "id": "we_3", "url": "https://other.example.test/hooks", "api_version": "2025-02-24.acacia" },
            { "id": "we_4", "url": "https://api.example.test/webhooks/stripe", "api_version": "2025-02-24.acacia" }
        ] }),
    );
    let found = app_endpoints("sk_test_x").await?;
    let pinned: Vec<(&str, bool)> = found.iter().map(|e| (e.id.as_str(), e.pinned())).collect();
    assert_eq!(pinned, [("we_1", true), ("we_2", false), ("we_4", false)], "another app's endpoint isn't listed");
    stripe.assert_sent(|r| r.header("stripe-version") == Some(API_VERSION));
    Ok(())
}
