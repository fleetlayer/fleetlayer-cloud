//! Hosted plans (sc-9503): signed webhook events only; a subscription sets the plan, its state and renewal, and its
//! end takes the plan away; an older event never undoes a newer one; Checkout keeps the trial; the billing owner
//! cancels renewal with the login alone; placeholder prices are never sold with a live key.

use app::billing::webhook::verify_signature;
use app::models::User;
use hmac::{Hmac, Mac};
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

async fn post(app: &Application, event: serde_json::Value) -> TestResponse {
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

#[laravel::test(app = stripe)]
async fn subscriptions_set_the_plan_and_older_events_change_nothing(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    member(org, "admin@example.com", "admin").await?;
    let meta = json!({ "organization_id": org.to_string() });
    post(
        &app,
        json!({ "type": "checkout.session.completed", "created": 100, "data": { "object": {
        "mode": "subscription", "subscription": "sub_1", "customer": "cus_1",
        "metadata": { "organization_id": org.to_string(), "plan": "team" } } } }),
    )
    .await
    .assert_ok();
    let state = || async {
        let row = db::query!(
            "SELECT plan, subscription_status, cancel_at_period_end, \
               extract(epoch FROM current_period_end)::bigint AS renews FROM organizations WHERE id = {org}"
        )
        .select_one()
        .await?
        .expect("the organization");
        Ok::<_, laravel::Error>((
            row.try_get::<String>("plan")?,
            row.try_get::<Option<String>>("subscription_status")?,
            row.try_get::<bool>("cancel_at_period_end")?,
            row.try_get::<Option<i64>>("renews")?,
        ))
    };
    assert_eq!(state().await?, ("team".into(), Some("active".into()), false, None));
    let changed: Option<i64> = db::query!("SELECT count(*) FROM emails WHERE kind = 'plan_changed'").scalar().await?;
    assert_eq!(changed, Some(1), "the billing contact hears of the new plan");

    // A change in the portal: the plan comes from the price, with its renewal and a cancellation.
    post(
        &app,
        json!({ "type": "customer.subscription.updated", "created": 200, "data": { "object": {
        "id": "sub_1", "customer": "cus_1", "status": "active", "cancel_at_period_end": true, "metadata": meta,
        "items": { "data": [ { "price": { "lookup_key": "fleetlayer_company_monthly" },
                               "current_period_end": 1_900_000_000 } ] } } } }),
    )
    .await
    .assert_ok();
    assert_eq!(state().await?, ("company".into(), Some("active".into()), true, Some(1_900_000_000)));

    post(
        &app,
        json!({ "type": "customer.subscription.updated", "created": 250, "data": { "object": {
        "id": "sub_1", "customer": "cus_1", "status": "past_due",
        "items": { "data": [ { "price": { "lookup_key": "fleetlayer_company_monthly" } } ] } } } }),
    )
    .await
    .assert_ok();
    let problem: Option<String> = db::query!("SELECT billing_problem FROM organizations WHERE id = {org}")
        .scalar::<Option<String>>()
        .await?
        .flatten();
    assert!(problem.is_some_and(|p| p.contains("payment failed")), "past due shows a problem");

    post(
        &app,
        json!({ "type": "customer.subscription.deleted", "created": 300, "data": { "object": {
        "id": "sub_1", "customer": "cus_1" } } }),
    )
    .await
    .assert_ok();
    assert_eq!(state().await?, ("none".into(), Some("canceled".into()), false, None));
    // A late "active" from before the cancellation changes nothing
    post(
        &app,
        json!({ "type": "customer.subscription.updated", "created": 200, "data": { "object": {
        "id": "sub_1", "customer": "cus_1", "status": "active" } } }),
    )
    .await
    .assert_ok()
    .assert_json_path("ignored", "an older event");
    assert_eq!(state().await?.0, "none");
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

async fn member(org: i64, email: &str, role: &str) -> laravel::Result<User> {
    let user = create!(User { pid: laravel::str::uuid7(), name: "Someone", email: email, staff: false }).await?;
    let id = user.id;
    db::query!(
        "INSERT INTO memberships (organization_id, user_id, role, source, created_at, updated_at) \
         VALUES ({org}, {id}, {role}, 'created', now(), now())"
    )
    .insert()
    .await?;
    Ok(user)
}

#[laravel::test(app = with_stripe_key)]
async fn admins_and_the_billing_owner_check_out_keeping_the_trial(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    let admin = member(org, "admin@example.com", "admin").await?;
    let reader = member(org, "reader@example.com", "member").await?;
    let outsider =
        create!(User { pid: laravel::str::uuid7(), name: "Out", email: "out@example.com", staff: false }).await?;
    // Every Stripe call answers with an object that has an ID, a URL and an empty list
    let stripe = client::fake()
        .with("api.stripe.com/*", json!({ "id": "cs_1", "url": "https://checkout.stripe.test/cs_1", "data": [] }));
    app.get("/api/ui/billing/plans")
        .await
        .assert_ok()
        .assert_json_path("stripe_enabled", true)
        .assert_json_path("trial_days", 14)
        .assert_json_path("plans.1.id", "team")
        .assert_json_path("plans.1.price_cents", 5_000);
    let checkout = |user: &User, plan: &str| {
        app.post("/api/ui/orgs/acme/billing/checkout")
            .acting_as(user)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "plan": plan }))
    };
    checkout(&outsider, "team").await.assert_status(404);
    checkout(&reader, "team").await.assert_status(403);
    checkout(&admin, "staff").await.assert_status(400);
    checkout(&admin, "free").await.assert_status(400);
    checkout(&admin, "team").await.assert_ok().assert_json_path("url", "https://checkout.stripe.test/cs_1");
    let customer: Option<String> = db::query!("SELECT stripe_customer_id FROM organizations WHERE id = {org}")
        .scalar::<Option<String>>()
        .await?
        .flatten();
    assert_eq!(customer.as_deref(), Some("cs_1"), "the Stripe customer is kept on the organization");
    let session = |r: &laravel::http::client::Request| r.url().ends_with("/v1/checkout/sessions");
    let body = |r: &laravel::http::client::Request| String::from_utf8_lossy(r.body()).into_owned();
    stripe.assert_sent(|r| session(r) && body(r).contains("trial_end"));
    // The billing owner checks out too, whatever their role; with the trial nearly over, it's charged at once.
    let reader_id = reader.id;
    db::query!(
        "UPDATE organizations SET billing_owner_id = {reader_id}, trial_ends_at = now() + interval '1 day' \
         WHERE id = {org}"
    )
    .update()
    .await?;
    let before = stripe.sent().len();
    checkout(&reader, "solo").await.assert_ok();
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
async fn placeholder_prices_are_never_sold_with_a_live_key(app: Application) -> laravel::Result<()> {
    if app::billing::PRICES_DECIDED {
        return Ok(()); // Real prices are sold with a live key.
    }
    let org = org().await?;
    let admin = member(org, "admin@example.com", "admin").await?;
    let stripe = client::fake().with("api.stripe.com/*", json!({ "id": "x", "url": "https://x.test", "data": [] }));
    let plans = app.get("/api/ui/billing/plans").await;
    plans.assert_ok().assert_json_path("stripe_enabled", false).assert_json_path("prices_decided", false);
    assert!(plans.json()["plans"][0]["price_cents"].is_null(), "no placeholder price is shown");
    app.post("/api/ui/orgs/acme/billing/checkout")
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "plan": "team" }))
        .await
        .assert_status(400);
    stripe.assert_nothing_sent();
    Ok(())
}

#[laravel::test(app = with_stripe_key)]
async fn the_billing_owner_cancels_renewal_with_the_login_alone(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    let _admin = member(org, "admin@example.com", "admin").await?;
    let owner = member(org, "owner@example.com", "read").await?;
    let other = member(org, "other@example.com", "member").await?;
    let owner_id = owner.id;
    db::query!(
        "UPDATE organizations SET billing_owner_id = {owner_id}, stripe_subscription_id = 'sub_1', \
           stripe_customer_id = 'cus_1', subscription_status = 'active', plan = 'team' WHERE id = {org}"
    )
    .update()
    .await?;
    let stripe = client::fake().with(
        "api.stripe.com/v1/subscriptions/sub_1",
        client::sequence()
            .push(json!({ "id": "sub_1", "cancel_at_period_end": true }))
            .push(json!({ "id": "sub_1", "cancel_at_period_end": false })),
    );
    let call = |user: &User, what: &str| {
        app.post(format!("/api/ui/orgs/acme/billing/{what}")).acting_as(user).header("sec-fetch-site", "same-origin")
    };
    call(&other, "cancel").await.assert_status(403);
    stripe.assert_nothing_sent();
    call(&owner, "cancel").await.assert_ok().assert_json_path("cancel_at_period_end", true);
    stripe.assert_sent(|r| {
        r.url().ends_with("/v1/subscriptions/sub_1") && String::from_utf8_lossy(r.body()) == "cancel_at_period_end=true"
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

#[test]
fn production_never_runs_on_a_test_key() {
    let stripe =
        |key: &str| app::config::Stripe { secret_key: Some(key.into()), webhook_secret: Some("whsec_x".into()) };
    assert!(app::billing::check(&stripe("sk_test_x"), true).is_err());
    assert!(app::billing::check(&stripe("rk_test_x"), true).is_err());
    assert!(app::billing::check(&stripe("rk_live_x"), true).is_ok());
    assert!(app::billing::check(&stripe("sk_test_x"), false).is_ok());
    // Unset, production doesn't start at all (tests/hosts.rs): there's no key to check
    let unset = app::config::Stripe { secret_key: None, webhook_secret: None };
    assert!(app::billing::check(&unset, false).is_ok());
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
