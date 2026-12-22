//! Emails: every kind renders; the outbox queues once per dedupe key and recipient, respects people's choices, and
//! sends through Postmark (faked), keeping a failed send pending for the next run.

use app::models::User;
use app::notify::{self, Kind, To, outbox};
use laravel::db;
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;

#[test]
fn every_email_renders() {
    let about = notify::About { org_name: "Acme", org_slug: "acme", app_url: "https://app.fleetlayer.test" };
    for (label, kind) in notify::render::samples() {
        let r = notify::render(&kind, &about);
        assert!(!r.subject.is_empty() && !r.text.is_empty() && r.html.contains("<"), "{label}");
    }
    write_the_emails_for_fleetlayers_own_review();
}

/// Every customer email ends by asking for a reply to questions (the team's sign-up and feedback notices are plain
/// text, not customer emails).
#[test]
fn every_email_asks_for_a_reply() {
    let about = notify::About { org_name: "Acme", org_slug: "acme", app_url: "https://app.fleetlayer.test" };
    for (label, kind) in notify::render::samples() {
        if matches!(kind, Kind::NewSignup { .. } | Kind::Feedback { .. }) {
            continue;
        }
        let r = notify::render(&kind, &about);
        for (part, body) in [("text", &r.text), ("html", &r.html)] {
            assert!(body.contains("Questions? Reply to this email."), "{label}, {part}");
        }
    }
}

#[test]
fn a_beta_invitation_offers_only_the_sign_ins_set_up_here() {
    let about = notify::About { org_name: "", org_slug: "", app_url: "https://app.fleetlayer.test" };
    let invite = |forges: &[&str]| {
        let forges = forges.iter().map(|f| (*f).to_string()).collect();
        notify::render(&Kind::BetaInvite { join_url: "https://x.test/join".into(), days: 14, forges }, &about).text
    };
    assert!(invite(&["google", "github"]).contains("sign in with Google, GitHub or a link by email"));
    assert!(invite(&["github"]).contains("sign in with GitHub or a link by email"));
    assert!(invite(&[]).contains("sign in with a link by email"));
    assert!(!invite(&["github"]).contains("Google"));
}

/// With `FLEETLAYER_EMAIL_SNAPSHOTS=<dir>`, every email as HTML and text, to look over by hand. CI doesn't set it yet:
/// screenshot tests in VisualCI are on the CI checklist (sc-9621).
fn write_the_emails_for_fleetlayers_own_review() {
    let Ok(dir) = std::env::var("FLEETLAYER_EMAIL_SNAPSHOTS") else { return };
    let dir = std::path::Path::new(&dir);
    std::fs::create_dir_all(dir).expect("making the email snapshot folder");
    let about = notify::About { org_name: "Acme", org_slug: "acme", app_url: "https://app.fleetlayer.ai" };
    for (_, kind) in notify::render::samples() {
        let r = notify::render(&kind, &about);
        let name = format!("{}-{}", kind.name(), slug(&r.subject));
        std::fs::write(dir.join(format!("{name}.html")), &r.html).expect("writing an email's HTML");
        std::fs::write(dir.join(format!("{name}.txt")), format!("Subject: {}\n\n{}", r.subject, r.text))
            .expect("writing an email's text");
    }
}

/// The first six words of a subject, lowercased and joined with dashes.
fn slug(s: &str) -> String {
    let s: String = s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    s.split('-').filter(|p| !p.is_empty()).take(6).collect::<Vec<_>>().join("-")
}

async fn org_with_admins() -> laravel::Result<(i64, User, User)> {
    let org: i64 = db::query!(
        "INSERT INTO organizations (pid, slug, name, created_at, updated_at) \
         VALUES (gen_random_uuid(), 'acme', 'Acme', now(), now()) RETURNING id"
    )
    .scalar()
    .await?
    .expect("an id");
    let ada = create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: false }).await?;
    let bea = create!(User { pid: laravel::str::uuid7(), name: "Bea", email: "bea@example.com", staff: false }).await?;
    for u in [ada.id, bea.id] {
        db::query!(
            "INSERT INTO memberships (organization_id, user_id, role, source, created_at, updated_at) \
             VALUES ({org}, {u}, 'admin', 'created', now(), now())"
        )
        .insert()
        .await?;
    }
    Ok((org, ada, bea))
}

fn postmark() -> Application {
    app::testing::configure().with_env("FLEETLAYER_POSTMARK_SERVER_TOKEN", "test-token").create()
}

#[laravel::test(app = postmark)]
async fn the_outbox_queues_once_and_sends(_app: Application) -> laravel::Result<()> {
    let (org, _ada, _bea) = org_with_admins().await?;
    let postmark = client::fake().with("api.postmarkapp.com/*", json!({ "MessageID": "x" }));
    // Both admins. The delivery job runs at once in tests (sync queue).
    assert_eq!(notify::queue(&Kind::TrialEnded, To::Admins(org), None, "trial_ended:1").await?, 2);
    assert_eq!(notify::queue(&Kind::TrialEnded, To::Admins(org), None, "trial_ended:1").await?, 0, "once per key");
    postmark.assert_sent_count(2);
    let sent: Option<i64> = db::query!("SELECT count(*) FROM emails WHERE state = 'sent'").scalar().await?;
    assert_eq!(sent, Some(2));
    Ok(())
}

fn postmark_stand_in() -> Application {
    app::testing::configure()
        .with_env("FLEETLAYER_POSTMARK_SERVER_TOKEN", "test-token")
        .with_env("FLEETLAYER_POSTMARK_API_URL", "http://127.0.0.1:5161/postmark/")
        .create()
}

/// The end-to-end tests' stand-in for Postmark (`FLEETLAYER_POSTMARK_API_URL`): in testing, emails go to it and
/// nothing goes to Postmark.
#[laravel::test(app = postmark_stand_in)]
async fn in_testing_emails_go_to_the_stand_in(_app: Application) -> laravel::Result<()> {
    let (org, _ada, _bea) = org_with_admins().await?;
    let fake = client::fake()
        .with("127.0.0.1:5161/postmark/email", json!({ "MessageID": "x" }))
        .with("api.postmarkapp.com/*", client::response().status(500).json(json!({ "Message": "the real one" })));
    assert_eq!(notify::queue(&Kind::RemovedFromOrg, To::Admins(org), None, "removed:stand-in").await?, 2);
    fake.assert_sent_count(2);
    let sent: Option<i64> = db::query!("SELECT count(*) FROM emails WHERE state = 'sent'").scalar().await?;
    assert_eq!(sent, Some(2));
    Ok(())
}

#[laravel::test(app = postmark)]
async fn a_failed_send_stays_pending_for_the_next_run(_app: Application) -> laravel::Result<()> {
    let (org, _ada, _bea) = org_with_admins().await?;
    let _postmark =
        client::fake().with("api.postmarkapp.com/*", client::response().status(500).json(json!({ "Message": "down" })));
    notify::queue(&Kind::RemovedFromOrg, To::Admins(org), None, "removed:1").await?;
    let rows = db::query!("SELECT state, attempts, last_error FROM emails ORDER BY id").select().await?;
    assert_eq!(rows.len(), 2);
    for r in rows {
        assert_eq!(r.try_get::<String>("state")?, "pending");
        assert_eq!(r.try_get::<i32>("attempts")?, 1);
        assert!(r.try_get::<String>("last_error")?.contains("down"));
    }
    assert!(outbox::oldest_unsent_seconds().await? >= 0);
    assert_eq!(outbox::failed_unresolved_count().await?, 0, "pending, not failed, after one attempt");
    Ok(())
}

/// A recipient Postmark has marked inactive (HTTP 422, ErrorCode 406) is final at once: failed and dismissed, never
/// retried, and `/status` doesn't count it.
#[laravel::test(app = postmark)]
async fn an_inactive_recipient_is_not_retried_or_counted(app: Application) -> laravel::Result<()> {
    let inactive = "You tried to send to recipient(s) that have been marked as inactive.";
    let postmark = client::fake().with(
        "api.postmarkapp.com/*",
        client::response().status(422).json(json!({ "ErrorCode": 406, "Message": inactive })),
    );
    notify::queue(&Kind::RemovedFromOrg, To::Address("gone@example.com".into()), None, "removed:inactive").await?;
    postmark.assert_sent_count(1);
    let r = db::query!("SELECT state, attempts, last_error, dismissed_at IS NOT NULL AS dismissed FROM emails")
        .select_one()
        .await?
        .expect("the email");
    assert_eq!(r.try_get::<String>("state")?, "failed");
    assert_eq!(r.try_get::<i32>("attempts")?, 1);
    assert!(r.try_get::<bool>("dismissed")?);
    let error = r.try_get::<String>("last_error")?;
    assert!(error.contains("inactive recipient (ErrorCode 406)") && error.contains(inactive), "{error}");
    // The next run sends nothing more.
    outbox::DeliverEmails.dispatch().await?;
    postmark.assert_sent_count(1);
    assert_eq!(outbox::failed_unresolved_count().await?, 0);
    app.get("/status").await.assert_json_path("emails_failed", 0);
    Ok(())
}

/// Any other refusal from Postmark, a 422 with another ErrorCode included, is retried and fails after five attempts,
/// counting in `/status`.
#[laravel::test(app = postmark)]
async fn another_refusal_still_counts_as_failed(app: Application) -> laravel::Result<()> {
    let _postmark = client::fake().with(
        "api.postmarkapp.com/*",
        client::response().status(422).json(json!({ "ErrorCode": 300, "Message": "Invalid 'To' address" })),
    );
    db::query!(
        "INSERT INTO emails (kind, dedupe_key, recipient, data, attempts) \
         VALUES ('removed_from_org', 'last-try', 'ada@example.com', '\"RemovedFromOrg\"', 4)"
    )
    .insert()
    .await?;
    outbox::DeliverEmails.dispatch().await?;
    let r = db::query!("SELECT state, last_error, dismissed_at IS NULL AS open FROM emails")
        .select_one()
        .await?
        .expect("it");
    assert_eq!(r.try_get::<String>("state")?, "failed");
    assert!(r.try_get::<bool>("open")?);
    assert!(r.try_get::<String>("last_error")?.contains("ErrorCode 300"));
    assert_eq!(outbox::failed_unresolved_count().await?, 1);
    app.get("/status").await.assert_json_path("emails_failed", 1);
    Ok(())
}

#[laravel::test(app = postmark)]
async fn claims_are_per_email_and_attempts_end_at_five(_app: Application) -> laravel::Result<()> {
    let postmark = client::fake().with("api.postmarkapp.com/*", json!({ "MessageID": "x" }));
    // A run that crashed during its fifth attempt, half an hour ago: failed, not sent a sixth time.
    db::query!(
        "INSERT INTO emails (kind, dedupe_key, recipient, data, attempts, claimed_at) \
         VALUES ('removed_from_org', 'crashed', 'ada@example.com', '\"RemovedFromOrg\"', 5, now() - interval '31 minutes')"
    )
    .insert()
    .await?;
    // Another run is sending this one right now: left alone.
    db::query!(
        "INSERT INTO emails (kind, dedupe_key, recipient, data, attempts, claimed_at) \
         VALUES ('removed_from_org', 'in-flight', 'bea@example.com', '\"RemovedFromOrg\"', 1, now() - interval '6 minutes')"
    )
    .insert()
    .await?;
    let config = app::config::Postmark {
        token: Some("test-token".into()),
        from: "Fleetlayer <support@fleetlayer.ai>".into(),
        reply_to: "support@fleetlayer.ai".into(),
        api_url: None,
    };
    assert_eq!(outbox::deliver(&config, "https://app.fleetlayer.ai").await?, 0);
    postmark.assert_nothing_sent();
    let state = |key: &'static str| async move {
        db::query!("SELECT state FROM emails WHERE dedupe_key = {key}").scalar::<String>().await
    };
    assert_eq!(state("crashed").await?.as_deref(), Some("failed"));
    assert_eq!(state("in-flight").await?.as_deref(), Some("pending"));
    Ok(())
}

/// An invitation names the role as the app's banner does: the Read role is "a read-only member", never "a read".
#[test]
fn invitations_name_each_role() {
    let about = notify::About { org_name: "Acme", org_slug: "acme", app_url: "https://app.fleetlayer.test" };
    for (role, words) in [("admin", "as an admin."), ("member", "as a member."), ("read", "as a read-only member.")] {
        let invited = notify::render(&Kind::Invited { inviter: "Ada".into(), role: role.into() }, &about);
        assert!(invited.text.contains(words), "{role}: {}", invited.text);
        let added = notify::render(&Kind::AddedToOrg { role: role.into() }, &about);
        assert!(added.text.contains(&words.replace("as ", "You're now ").replace('.', " of Acme")), "{}", added.text);
    }
}
