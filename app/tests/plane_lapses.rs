//! A lapsed organization's hosted plane (sc-10756): its admins hear at once, it's suspended a week later, they hear
//! a week before its data is deleted, and paying resumes it (`app::billing::lapse`). The provisioner is faked.

use app::billing::lapse::run;
use app::cells::Provisioner;
use app::models::User;
use app::testing::fixtures;
use laravel::db;
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;

fn sellable_with_cells() -> Application {
    app::testing::with_cells().with_env("FLEETLAYER_STRIPE_SECRET_KEY", "sk_test_123").create()
}

fn provisioner() -> Provisioner {
    let config = laravel::config();
    Provisioner::from_settings(&config.section::<app::config::Config>().cells).unwrap().expect("a provisioner")
}

/// Acme, its trial over with no plan, an admin, and its plane `acme` running.
async fn lapsed_org() -> laravel::Result<i64> {
    let ada = create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: false }).await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &ada, "admin").await?;
    let org_id = acme.id;
    db::query!("UPDATE organizations SET trial_ends_at = now() - interval '1 day' WHERE id = {org_id}")
        .update()
        .await?;
    db::query!(
        "INSERT INTO planes (pid, organization_id, name, region, state, sent_at, api_url) \
         VALUES (gen_random_uuid(), {org_id}, 'acme', 'eu', 'ready', now() - interval '20 days', \
           'https://acme.eu.cells.example')"
    )
    .insert()
    .await?;
    Ok(org_id)
}

async fn emails(kind: &str) -> laravel::Result<i64> {
    let kind = kind.to_string();
    Ok(db::query!("SELECT count(*) FROM emails WHERE kind = {kind} AND recipient = 'ada@example.com'")
        .scalar::<i64>()
        .await?
        .unwrap_or(0))
}

fn sent_to(fake: &client::HttpFake, verb: &str) -> usize {
    let path = format!("/v1/cells/acme/{verb}");
    fake.sent().iter().filter(|r| r.url().to_string().ends_with(&path)).count()
}

#[laravel::test(app = sellable_with_cells)]
async fn a_lapsed_plane_is_warned_suspended_and_resumed_on_payment(app: Application) -> laravel::Result<()> {
    let org_id = lapsed_org().await?;
    let fake = client::fake()
        .with(
            "provisioner.test:7701/v1/cells/acme/suspend",
            json!({ "name": "acme", "suspended_reasons": ["unpaid"], "purge_at": "2027-01-13T10:00:00Z" }),
        )
        .with("provisioner.test:7701/v1/cells/acme/resume", json!({ "name": "acme", "suspended_reasons": [] }));
    let p = provisioner();

    // At once: the admins hear when it stops, and nothing is suspended yet
    assert!(run(Some(&p), true).await?.is_empty());
    assert_eq!(emails("plane_lapsing").await?, 1);
    assert_eq!(sent_to(&fake, "suspend"), 0);
    assert!(run(Some(&p), true).await?.is_empty());
    assert_eq!(emails("plane_lapsing").await?, 1, "once");
    // It names the address the cell publishes, not one built from the name (sc-10918)
    let data: Option<String> =
        db::query!("SELECT data::text FROM emails WHERE kind = 'plane_lapsing'").scalar().await?;
    assert!(data.as_deref().is_some_and(|d| d.contains("\"acme.eu.cells.example\"")), "{data:?}");
    // The card says when it stops
    let ada = User::first_where(User::email.eq("ada@example.com")).await?.expect("Ada");
    let page = app.get("/api/ui/orgs/acme/planes").acting_as(&ada).await;
    assert_eq!(page.json()["planes"][0]["lapse"]["suspended"], false, "{}", page.json());
    assert!(page.json()["planes"][0]["lapse"]["stops_at"].as_str().is_some());

    // A week later: suspended for unpaid, with the provisioner's purge date recorded and told
    db::query!("UPDATE organizations SET lapsed_at = now() - interval '7 days 1 minute' WHERE id = {org_id}")
        .update()
        .await?;
    assert!(run(Some(&p), true).await?.is_empty());
    assert_eq!(sent_to(&fake, "suspend"), 1);
    fake.assert_sent(|r| r.url().to_string().ends_with("/suspend") && r.body() == br#"{"reason":"unpaid"}"#);
    let purge: Option<String> = db::query!(
        "SELECT to_char(purge_at AT TIME ZONE 'UTC', 'YYYY-MM-DD') FROM planes WHERE unpaid_suspended_at IS NOT NULL"
    )
    .scalar()
    .await?;
    assert_eq!(purge.as_deref(), Some("2027-01-13"));
    assert_eq!(emails("plane_suspended").await?, 1);
    let page = app.get("/api/ui/orgs/acme/planes").acting_as(&ada).await;
    assert_eq!(page.json()["planes"][0]["lapse"], json!({ "suspended": true, "purge_at": "2027-01-13T10:00:00Z" }));
    let body: Option<String> =
        db::query!("SELECT data::text FROM emails WHERE kind = 'plane_suspended'").scalar().await?;
    assert!(body.is_some_and(|b| b.contains("13 January 2027")), "the deletion date");
    assert!(run(Some(&p), true).await?.is_empty());
    assert_eq!(sent_to(&fake, "suspend"), 1, "suspended once");
    assert_eq!(emails("plane_deletion_soon").await?, 0, "not yet");

    // A week before the deletion: once more
    db::query!("UPDATE planes SET purge_at = now() + interval '6 days'").update().await?;
    assert!(run(Some(&p), true).await?.is_empty());
    assert_eq!(emails("plane_deletion_soon").await?, 1);

    // Paid: resumed, and the lapse forgotten
    db::query!(
        "UPDATE organizations SET stripe_subscription_id = 'sub_1', subscription_status = 'active' WHERE id = {org_id}"
    )
    .update()
    .await?;
    assert!(run(Some(&p), true).await?.is_empty());
    assert_eq!(sent_to(&fake, "resume"), 1);
    fake.assert_sent(|r| r.url().to_string().ends_with("/resume") && r.body() == br#"{"reason":"unpaid"}"#);
    let left: Option<i64> =
        db::query!("SELECT count(*) FROM planes WHERE unpaid_suspended_at IS NOT NULL OR purge_at IS NOT NULL")
            .scalar()
            .await?;
    assert_eq!(left, Some(0));
    let lapsed: Option<bool> =
        db::query!("SELECT lapsed_at IS NOT NULL FROM organizations WHERE id = {org_id}").scalar().await?;
    assert_eq!(lapsed, Some(false));
    let page = app.get("/api/ui/orgs/acme/planes").acting_as(&ada).await;
    assert_eq!(page.json()["planes"][0]["lapse"], serde_json::Value::Null);
    Ok(())
}

#[laravel::test(app = sellable_with_cells)]
async fn a_suspension_that_fails_is_a_problem_and_tried_again(app: Application) -> laravel::Result<()> {
    let org_id = lapsed_org().await?;
    db::query!("UPDATE organizations SET lapsed_at = now() - interval '8 days' WHERE id = {org_id}").update().await?;
    let fake = client::fake().with(
        "provisioner.test:7701/v1/cells/acme/suspend",
        client::sequence()
            .push(client::response().status(503).json(json!({})))
            .push(json!({ "suspended_reasons": ["unpaid"], "purge_at": "2027-01-13T10:00:00Z" })),
    );
    let p = provisioner();
    let problems = run(Some(&p), true).await?;
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("HTTP 503"), "{problems:?}");
    assert_eq!(emails("plane_suspended").await?, 0, "nothing said before it happened");
    assert!(run(None, true).await?.iter().any(|p| p.contains("isn't configured")), "no provisioner is a problem too");

    assert!(run(Some(&p), true).await?.is_empty());
    assert_eq!(emails("plane_suspended").await?, 1);
    assert_eq!(sent_to(&fake, "suspend"), 2);
    let _ = app;
    Ok(())
}

#[laravel::test(app = sellable_with_cells)]
async fn an_organization_in_good_standing_is_left_alone(app: Application) -> laravel::Result<()> {
    let org_id = lapsed_org().await?;
    db::query!("UPDATE organizations SET trial_ends_at = now() + interval '3 days' WHERE id = {org_id}")
        .update()
        .await?;
    let fake = client::fake();
    assert!(run(Some(&provisioner()), true).await?.is_empty());
    assert!(fake.sent().is_empty());
    assert_eq!(emails("plane_lapsing").await?, 0);
    let _ = app;
    Ok(())
}

#[laravel::test(app = sellable_with_cells)]
async fn a_suspension_with_no_purge_date_is_recorded_and_told_without_one(app: Application) -> laravel::Result<()> {
    let org_id = lapsed_org().await?;
    db::query!("UPDATE organizations SET lapsed_at = now() - interval '8 days' WHERE id = {org_id}").update().await?;
    // What the provisioner answers until it deletes (sc-10772)
    let fake = client::fake().with(
        "provisioner.test:7701/v1/cells/acme/suspend",
        json!({ "name": "acme", "suspended_reasons": ["unpaid"], "purge_at": null }),
    );
    let p = provisioner();
    assert!(run(Some(&p), true).await?.is_empty());
    let recorded: Option<bool> =
        db::query!("SELECT unpaid_suspended_at IS NOT NULL AND purge_at IS NULL FROM planes").scalar().await?;
    assert_eq!(recorded, Some(true));
    assert_eq!(emails("plane_suspended").await?, 1);
    let body: Option<String> =
        db::query!("SELECT data::text FROM emails WHERE kind = 'plane_suspended'").scalar().await?;
    assert!(body.is_some_and(|b| b.contains(r#""deleted_on": null"#) || b.contains(r#""deleted_on":null"#)));
    assert!(run(Some(&p), true).await?.is_empty());
    assert_eq!(sent_to(&fake, "suspend"), 1, "suspended once");
    assert_eq!(emails("plane_deletion_soon").await?, 0, "no date to warn about");
    let _ = app;
    Ok(())
}

#[laravel::test(app = sellable_with_cells)]
async fn paying_resumes_a_suspension_the_app_never_recorded(app: Application) -> laravel::Result<()> {
    // The cell was suspended, but the app didn't record it (a crash, an old answer it refused)
    let org_id = lapsed_org().await?;
    db::query!(
        "UPDATE organizations SET lapsed_at = now() - interval '8 days', stripe_subscription_id = 'sub_1', \
           subscription_status = 'active' WHERE id = {org_id}"
    )
    .update()
    .await?;
    let fake = client::fake()
        .with("provisioner.test:7701/v1/cells/acme/resume", json!({ "name": "acme", "suspended_reasons": [] }));
    assert!(run(Some(&provisioner()), true).await?.is_empty());
    assert_eq!(sent_to(&fake, "resume"), 1);
    let lapsed: Option<bool> =
        db::query!("SELECT lapsed_at IS NOT NULL FROM organizations WHERE id = {org_id}").scalar().await?;
    assert_eq!(lapsed, Some(false), "forgotten once resumed");
    let _ = app;
    Ok(())
}

#[laravel::test(app = sellable_with_cells)]
async fn a_failed_resume_keeps_the_lapse_and_resuming_happens_when_plans_cant_be_bought(
    app: Application,
) -> laravel::Result<()> {
    let org_id = lapsed_org().await?;
    db::query!(
        "UPDATE organizations SET lapsed_at = now() - interval '8 days', stripe_subscription_id = 'sub_1', \
           subscription_status = 'active' WHERE id = {org_id}"
    )
    .update()
    .await?;
    db::query!("UPDATE planes SET unpaid_suspended_at = now()").update().await?;
    let fake = client::fake().with(
        "provisioner.test:7701/v1/cells/acme/resume",
        client::sequence()
            .push(client::response().status(503).json(json!({})))
            .push(json!({ "name": "acme", "suspended_reasons": [] })),
    );
    let p = provisioner();
    assert_eq!(run(Some(&p), false).await?.len(), 1, "a problem");
    let lapsed: Option<bool> =
        db::query!("SELECT lapsed_at IS NOT NULL FROM organizations WHERE id = {org_id}").scalar().await?;
    assert_eq!(lapsed, Some(true), "kept until it resumes");
    assert!(run(Some(&p), false).await?.is_empty());
    assert_eq!(sent_to(&fake, "resume"), 2);
    let left: Option<i64> =
        db::query!("SELECT count(*) FROM planes WHERE unpaid_suspended_at IS NOT NULL").scalar().await?;
    assert_eq!(left, Some(0));
    let _ = app;
    Ok(())
}

#[laravel::test(app = sellable_with_cells)]
async fn nothing_lapses_while_the_plans_cant_be_bought(app: Application) -> laravel::Result<()> {
    let org_id = lapsed_org().await?;
    db::query!("UPDATE organizations SET lapsed_at = now() - interval '8 days' WHERE id = {org_id}").update().await?;
    let fake = client::fake();
    assert!(run(Some(&provisioner()), false).await?.is_empty());
    assert!(fake.sent().is_empty());
    assert_eq!(emails("plane_lapsing").await?, 0);
    let _ = app;
    Ok(())
}
