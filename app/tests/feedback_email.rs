//! The team hears about each piece of feedback once, by email (`app::domain::feedback_email`, sc-10884); a request
//! sent before its sender's sign-up email goes in that email instead; `/status` counts feedback left waiting.

use app::models::User;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;

async fn person(name: &str, email: &str) -> laravel::Result<User> {
    create!(User { pid: laravel::str::uuid7(), name: name, email: email, staff: false }).await
}

/// The team's emails of `kind`, as (dedupe key, data).
async fn team_emails(kind: &str) -> laravel::Result<Vec<(String, String)>> {
    db::query!(
        "SELECT dedupe_key, data::text AS data FROM emails \
         WHERE kind = {kind} AND recipient = 'support@fleetlayer.ai' ORDER BY id"
    )
    .select()
    .await?
    .iter()
    .map(|r| Ok((r.try_get("dedupe_key")?, r.try_get("data")?)))
    .collect()
}

async fn notified(title: &str) -> laravel::Result<bool> {
    Ok(db::query!("SELECT notified_at IS NOT NULL FROM feedback WHERE title = {title}")
        .scalar::<bool>()
        .await?
        .unwrap_or(false))
}

fn ask<'a>(app: &'a Application, who: &'a User, text: &str) -> laravel::testing::TestRequest {
    app.post("/api/ui/requests").acting_as(who).header("sec-fetch-site", "same-origin").json(json!({ "text": text }))
}

#[laravel::test]
async fn a_request_after_the_sign_up_email_reaches_the_team_once(app: Application) -> laravel::Result<()> {
    let ada = person("Ada", "ada@example.com").await?;
    let id = ada.id;
    db::query!("UPDATE users SET signup_notified_at = now() WHERE id = {id}").update().await?;

    ask(&app, &ada, "Bitbucket support\nWe use Bitbucket Pipelines.").await.assert_ok();
    let sent = team_emails("feedback").await?;
    assert_eq!(sent.len(), 1, "sent as it arrives: {sent:?}");
    let (key, data) = &sent[0];
    assert!(key.starts_with("feedback:"), "{key}");
    for part in ["Fleetlayer request: Bitbucket support", "We use Bitbucket Pipelines.", "Ada <ada@example.com>"] {
        assert!(data.contains(part), "{part}: {data}");
    }
    let data: serde_json::Value = serde_json::from_str(data)?;
    assert_eq!(data["Feedback"]["reply_to"], "ada@example.com", "replying reaches Ada: {data}");
    assert!(notified("Bitbucket support").await?);

    // Once only: the schedule's next run finds nothing
    app::domain::feedback_email::NotifyFeedback.dispatch().await?;
    assert_eq!(team_emails("feedback").await?.len(), 1);
    Ok(())
}

#[laravel::test]
async fn a_request_before_the_sign_up_email_goes_in_it(app: Application) -> laravel::Result<()> {
    let bea = person("Bea", "bea@example.com").await?;
    let id = bea.id;
    db::query!("UPDATE users SET heard_about_pending = true WHERE id = {id}").update().await?;

    ask(&app, &bea, "GitLab runners").await.assert_ok();
    assert!(team_emails("feedback").await?.is_empty(), "it waits for the sign-up email");
    assert!(!notified("GitLab runners").await?);

    app.post("/api/ui/me/heard-about")
        .acting_as(&bea)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "source": "ai_assistant", "detail": "Claude" }))
        .await
        .assert_ok();
    let signups = team_emails("new_signup").await?;
    assert!(signups.len() == 1 && signups[0].1.contains("GitLab runners"), "{signups:?}");
    assert!(notified("GitLab runners").await?, "the sign-up email carried it");
    app::domain::feedback_email::NotifyFeedback.dispatch().await?;
    assert!(team_emails("feedback").await?.is_empty(), "never twice");
    Ok(())
}

#[laravel::test]
async fn an_agents_report_and_feedback_left_waiting(app: Application) -> laravel::Result<()> {
    // Stored without an email (as before sc-10884, or by a run that failed): the next run sends it
    db::query!(
        "INSERT INTO feedback (pid, account, title, kind, description, source, channel, tool, error, created_at, \
           updated_at) \
         VALUES (gen_random_uuid(), 'token:7', 'The CLI hangs', 'bug', 'fleetlayer up never returns.', 'agent', \
           'api', 'fleetlayer up', 'timed out after 300s', now() - interval '2 hours', now())"
    )
    .insert()
    .await?;
    let status = app.get("/status").await;
    status.assert_ok().assert_json_path("feedback_unemailed", 1);

    app::domain::feedback_email::NotifyFeedback.dispatch().await?;
    let sent = team_emails("feedback").await?;
    assert_eq!(sent.len(), 1);
    let data = &sent[0].1;
    for part in ["Fleetlayer bug: The CLI hangs", "From: no account", "Tool: fleetlayer up", "Error: timed out"] {
        assert!(data.contains(part), "{part}: {data}");
    }
    let data: serde_json::Value = serde_json::from_str(data)?;
    assert!(data["Feedback"]["reply_to"].is_null(), "nobody to reply to: {data}");
    app.get("/status").await.assert_json_path("feedback_unemailed", 0);
    Ok(())
}
