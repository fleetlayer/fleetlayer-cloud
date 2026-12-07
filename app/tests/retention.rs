//! Retention (`app::retention`): sent emails lose their bodies after 30 days and their rows after a year, staff actions
//! go after three years, sessions and failed jobs 30 days after they were last used or failed.

use laravel::db;
use laravel::testing::prelude::*;

/// An outbox row `age` ago (a Postgres interval), in `state`, dismissed or not.
async fn email(key: &str, state: &str, age: &str, dismissed: bool) -> laravel::Result<()> {
    db::query!(
        "INSERT INTO emails (kind, dedupe_key, recipient, data, subject, text_body, html_body, state, sent_at, \
           dismissed_at, created_at) \
         VALUES ('sign_in_link', {key}, 'ada@example.com', '{{\"url\":\"x\"}}'::jsonb, 'Sign in', 'Hi Ada', '<p>Hi</p>', \
           {state}, CASE WHEN {state} = 'sent' THEN now() - {age}::interval END, \
           CASE WHEN {dismissed} THEN now() - {age}::interval END, now() - {age}::interval)"
    )
    .insert()
    .await?;
    Ok(())
}

/// The email's (body kept, row kept).
async fn kept(key: &str) -> laravel::Result<(bool, bool)> {
    let body =
        db::query!("SELECT text_body IS NOT NULL AND data <> '{{}}'::jsonb FROM emails WHERE dedupe_key = {key}")
            .scalar::<bool>()
            .await?;
    Ok((body.unwrap_or(false), body.is_some()))
}

#[laravel::test]
async fn old_records_go_after_their_periods(_app: Application) -> laravel::Result<()> {
    email("fresh", "sent", "29 days", false).await?;
    email("month", "sent", "31 days", false).await?;
    email("failing", "failed", "40 days", false).await?;
    email("dismissed", "failed", "40 days", true).await?;
    email("year", "sent", "366 days", false).await?;
    email("waiting", "pending", "400 days", false).await?;
    for age in ["1094 days", "1096 days"] {
        db::query!(
            "INSERT INTO admin_audit (client, tool, ok, created_at) VALUES ('test', 'x', true, now() - {age}::interval)"
        )
        .insert()
        .await?;
    }
    for (id, age) in [("recent", "29 days"), ("stale", "31 days")] {
        db::query!("INSERT INTO sessions (id, payload, last_activity) VALUES ({id}, '', now() - {age}::interval)")
            .insert()
            .await?;
        db::query!(
            "INSERT INTO failed_jobs (job_id, connection, queue, payload, error, failed_at) \
             VALUES ({id}, 'database', 'default', '{{}}', 'boom', now() - {age}::interval)"
        )
        .insert()
        .await?;
    }

    let pruned = app::retention::prune().await?;
    assert_eq!(
        (pruned.email_bodies, pruned.emails, pruned.admin_audit, pruned.sessions, pruned.failed_jobs),
        (3, 1, 1, 1, 1),
        "{pruned:?}"
    );
    assert_eq!(kept("fresh").await?, (true, true));
    assert_eq!(kept("month").await?, (false, true), "the body goes, the row stays for the record");
    assert_eq!(kept("failing").await?, (true, true), "staff can still retry it");
    assert_eq!(kept("dismissed").await?, (false, true));
    assert_eq!(kept("year").await?, (false, false));
    assert_eq!(kept("waiting").await?, (true, true), "nothing still to send is touched");
    let left = db::query!(
        "SELECT (SELECT COUNT(*) FROM admin_audit) + (SELECT COUNT(*) FROM sessions WHERE id = 'recent') \
           + (SELECT COUNT(*) FROM failed_jobs WHERE job_id = 'recent')"
    )
    .scalar::<i64>()
    .await?;
    assert_eq!(left, Some(3), "the newer staff action, session and failed job stay");

    let again = app::retention::prune().await?;
    assert_eq!(again.email_bodies + again.emails + again.admin_audit + again.sessions + again.failed_jobs, 0);
    Ok(())
}
