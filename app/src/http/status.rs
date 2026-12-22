//! `GET /status`: the deployed commit and how the background work is keeping up, for uptime checks and alerts (each
//! number has a threshold in Gatus). From VisualCI (Apache-2.0, changed: the numbers).

use axum::Json;
use laravel::db;
use serde_json::{Value, json};

/// The commit this build of the app came from (`BUILD_SHA` at compile time).
pub const COMMIT: &str = match option_env!("BUILD_SHA") {
    Some(sha) => sha,
    None => "dev",
};

pub async fn status() -> axum::response::Response {
    use axum::response::IntoResponse;
    match numbers().await {
        Ok(body) => body.into_response(),
        // Every connection busy, or the database down: a fast 503 that Gatus alerts on, never a hang.
        Err(e) => {
            tracing::error!(error = %e, "status: the database didn't answer");
            let mut response = (
                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "ok": false, "commit": COMMIT, "database": if super::busy(&e) { "busy" } else { "error" } })),
            )
                .into_response();
            response.headers_mut().insert(axum::http::header::RETRY_AFTER, super::RETRY_AFTER_SECONDS.into());
            response
        }
    }
}

async fn numbers() -> laravel::Result<Json<Value>> {
    let stale = crate::domain::feedback_email::STALE_MINUTES;
    let row = db::query!(
        "SELECT \
           (SELECT COUNT(*) FROM jobs WHERE reserved_at IS NULL)::BIGINT AS jobs_waiting, \
           COALESCE((SELECT EXTRACT(EPOCH FROM now() - MIN(available_at)) FROM jobs \
             WHERE reserved_at IS NULL AND available_at <= now()), 0)::BIGINT AS oldest_job_seconds, \
           (SELECT COUNT(*) FROM failed_jobs WHERE failed_at > now() - interval '24 hours')::BIGINT AS jobs_failed, \
           (SELECT COUNT(*) FROM emails WHERE state = 'pending')::BIGINT AS emails_pending, \
           COALESCE((SELECT EXTRACT(EPOCH FROM now() - MIN(created_at)) FROM emails WHERE state = 'pending'), 0)::BIGINT \
             AS oldest_pending_email_seconds, \
           (SELECT COUNT(*) FROM emails WHERE state = 'failed' AND dismissed_at IS NULL)::BIGINT AS emails_failed, \
           (SELECT COUNT(*) FROM waitlist)::BIGINT AS waitlist, \
           (SELECT COUNT(*) FROM waitlist WHERE confirmed_at IS NOT NULL)::BIGINT AS waitlist_confirmed, \
           COALESCE((SELECT EXTRACT(EPOCH FROM now() - MIN(created_at)) FROM waitlist WHERE confirmed_at IS NULL), 0)::BIGINT \
             AS oldest_unconfirmed_seconds, \
           (SELECT COUNT(*) FROM feedback WHERE notified_at IS NULL \
             AND created_at < now() - make_interval(mins => {stale}::int))::BIGINT AS feedback_unemailed"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::Error::msg("no status row"))?;
    let get = |k: &str| -> laravel::Result<i64> { row.try_get::<i64>(k) };
    Ok(Json(json!({
        "ok": true,
        "commit": COMMIT,
        // Jobs waiting for the worker, and how long the oldest has waited: past a few minutes, the worker has stopped.
        "jobs_waiting": get("jobs_waiting")?,
        "oldest_job_seconds": get("oldest_job_seconds")?,
        // Jobs that used up their retries in the last day.
        "jobs_failed": get("jobs_failed")?,
        // Emails not yet sent, and the oldest's age: delivery runs right after an email is queued and every five
        // minutes, so past fifteen minutes Postmark is refusing or delivery has stopped.
        "emails_pending": get("emails_pending")?,
        "oldest_pending_email_seconds": get("oldest_pending_email_seconds")?,
        // Emails that failed five times, for staff to retry or dismiss: always 0. A recipient Postmark has marked
        // inactive doesn't count: that email is dismissed as it fails, as no retry can deliver it.
        "emails_failed": get("emails_failed")?,
        "waitlist": get("waitlist")?,
        "waitlist_confirmed": get("waitlist_confirmed")?,
        // The hourly prune deletes unconfirmed addresses after a week, so past eight days it has stopped.
        "oldest_unconfirmed_seconds": get("oldest_unconfirmed_seconds")?,
        // Days until /.well-known/security.txt expires: under 30, set a new Expires date (`security_txt.rs`).
        // Feedback the team hasn't been emailed about after half an hour (`feedback_email.rs`): always 0.
        "feedback_unemailed": get("feedback_unemailed")?,
        "security_txt_days_left": super::security_txt::days_left(laravel::time::Timestamp::now()),
    })))
}
