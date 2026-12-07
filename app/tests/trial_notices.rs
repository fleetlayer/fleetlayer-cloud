//! The trial's emails: three days before its end and once it's over, once each, to the billing contact, only for an
//! organization with no plan whose trial it lived through.

use app::billing::notices::{run, scheduled};
use app::testing::fixtures::user_in;
use laravel::db;
use laravel::testing::prelude::*;

/// An organization made `made` days ago whose trial ends in `ends` days (negative: ended), with an admin.
async fn org(slug: &str, made: i32, ends: f64) -> laravel::Result<i64> {
    let id: i64 = db::query!(
        "INSERT INTO organizations (pid, slug, name, created_at, updated_at, trial_ends_at) \
         VALUES (gen_random_uuid(), {slug}, {slug}, now() - make_interval(days => {made}), now(), \
           now() + make_interval(secs => {ends} * 86400)) RETURNING id"
    )
    .scalar()
    .await?
    .expect("an id");
    user_in(id, &format!("admin@{slug}.example"), "admin").await?;
    Ok(id)
}

async fn emails() -> laravel::Result<Vec<(String, String, String)>> {
    db::query!("SELECT kind, recipient, data::text AS data FROM emails ORDER BY recipient, kind")
        .select()
        .await?
        .iter()
        .map(|r| Ok((r.try_get("kind")?, r.try_get("recipient")?, r.try_get("data")?)))
        .collect()
}

#[laravel::test]
async fn the_trial_ending_and_its_end_are_each_emailed_once(app: Application) -> laravel::Result<()> {
    org("ending", 11, 2.5).await?;
    org("ended", 15, -1.0).await?;
    org("later", 5, 9.0).await?;
    org("long-ago", 30, -16.0).await?;
    // Made after its person's trial was over: it never had one to end
    org("lapsed-from-start", 1, -5.0).await?;
    let paid = org("paid", 11, 2.5).await?;
    db::query!(
        "UPDATE organizations SET stripe_subscription_id = 'sub_1', subscription_status = 'trialing' WHERE id = {paid}"
    )
    .update()
    .await?;
    let staff = org("staff", 11, -1.0).await?;
    db::query!("UPDATE organizations SET plan = 'staff' WHERE id = {staff}").update().await?;
    // An ended subscription is no plan: it hears too
    let gone = org("gone", 12, 1.5).await?;
    db::query!(
        "UPDATE organizations SET stripe_subscription_id = 'sub_2', subscription_status = 'canceled' WHERE id = {gone}"
    )
    .update()
    .await?;

    assert_eq!(run().await?, Vec::<String>::new(), "every email due was queued");
    let sent = emails().await?;
    let got: Vec<(&str, &str)> = sent.iter().map(|(k, r, _)| (k.as_str(), r.as_str())).collect();
    assert_eq!(
        got,
        vec![
            ("trial_ended", "admin@ended.example"),
            ("trial_ending", "admin@ending.example"),
            ("trial_ending", "admin@gone.example"),
        ]
    );
    let data: serde_json::Value = serde_json::from_str(&sent[1].2).expect("the email's data");
    // Two and a half days ahead: two or three calendar days, by the hour it runs
    assert!(matches!(data["TrialEnding"]["days"].as_i64(), Some(2 | 3)), "{data}");
    assert!(data["TrialEnding"]["ends"].as_str().is_some_and(|e| e.ends_with(" 2026") || e.ends_with(" 2027")));

    // The next hour's run sends nothing new
    run().await?;
    assert_eq!(emails().await?.len(), 3, "once each");
    let _ = app;
    Ok(())
}

#[laravel::test]
async fn nothing_goes_while_the_plans_cant_be_bought(app: Application) -> laravel::Result<()> {
    // Without a Stripe key (as production runs today) the scheduled task sends nothing
    org("ending", 11, 2.5).await?;
    scheduled().await?;
    assert!(emails().await?.is_empty(), "no plan can be chosen, so no email says to choose one");
    let _ = app;
    Ok(())
}

fn with_stripe_key() -> Application {
    app::testing::configure().with_env("FLEETLAYER_STRIPE_SECRET_KEY", "sk_test_123").create()
}

#[laravel::test(app = with_stripe_key)]
async fn with_a_test_key_the_scheduled_run_sends_them(app: Application) -> laravel::Result<()> {
    org("ending", 11, 2.5).await?;
    scheduled().await?;
    assert_eq!(emails().await?.len(), 1);
    let _ = app;
    Ok(())
}
