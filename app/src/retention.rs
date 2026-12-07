//! How long personal data is kept, past what each feature prunes itself (the waitlist, sign-in links, invitations and
//! device codes: `crate::waitlist::prune` and those it calls). docs/design.md lists every period, and the privacy
//! policy states them: change a default here, there and in the policy together. [`prune`] runs hourly with the
//! waitlist's prune, under its heartbeat (`crate::console`).

use laravel::db;

/// How long each kind of record is kept, in days. Each is also stated in the privacy policy.
#[derive(Clone, envschema::Settings)]
#[settings(title = "Retention")]
pub struct Retention {
    /// Days after an email went before its body and data (links, names, amounts) are cleared. The row stays, with its
    /// kind, recipient, subject and time, as the record that it was sent. A failed email keeps its body until staff
    /// retry or dismiss it, then this long from its dismissal.
    #[env("FLEETLAYER_RETAIN_EMAIL_BODY_DAYS", default = 30)]
    pub email_body_days: i32,
    /// Days before the outbox's sent and failed rows are deleted.
    #[env("FLEETLAYER_RETAIN_EMAIL_DAYS", default = 365)]
    pub email_days: i32,
    /// Days staff actions (`admin_audit`, the security record) are kept.
    #[env("FLEETLAYER_RETAIN_ADMIN_AUDIT_DAYS", default = 1095)]
    pub admin_audit_days: i32,
    /// Days after a sign-in session's last request before its row is deleted. Sessions end after `SESSION_LIFETIME`
    /// idle; Laravel collects them only on a share of requests.
    #[env("FLEETLAYER_RETAIN_SESSION_DAYS", default = 30)]
    pub session_days: i32,
    /// Days jobs that failed every retry are kept (their payloads can hold addresses).
    #[env("FLEETLAYER_RETAIN_FAILED_JOB_DAYS", default = 30)]
    pub failed_job_days: i32,
}

/// What [`prune`] removed.
#[derive(Debug, Default)]
pub struct Pruned {
    pub email_bodies: u64,
    pub emails: u64,
    pub admin_audit: u64,
    pub sessions: u64,
    pub failed_jobs: u64,
    /// Deleted accounts past their `purge_at` (`crate::auth::account_delete`).
    pub accounts: u64,
}

/// Clears and deletes what's past its period.
///
/// # Errors
/// On a database error.
pub async fn prune() -> laravel::Result<Pruned> {
    let config = laravel::config();
    let r = config.section::<Retention>();
    let (body, rows, audit, sessions, jobs) =
        (r.email_body_days, r.email_days, r.admin_audit_days, r.session_days, r.failed_job_days);
    let email_bodies = db::query!(
        "UPDATE emails SET data = '{{}}'::jsonb, text_body = NULL, html_body = NULL, updated_at = now() \
         WHERE COALESCE(sent_at, dismissed_at) < now() - make_interval(days => {body}) \
           AND (data <> '{{}}'::jsonb OR text_body IS NOT NULL OR html_body IS NOT NULL)"
    )
    .update()
    .await?;
    let emails = db::query!(
        "DELETE FROM emails WHERE state <> 'pending' AND created_at < now() - make_interval(days => {rows})"
    )
    .delete()
    .await?;
    let admin_audit = db::query!("DELETE FROM admin_audit WHERE created_at < now() - make_interval(days => {audit})")
        .delete()
        .await?;
    let sessions = db::query!("DELETE FROM sessions WHERE last_activity < now() - make_interval(days => {sessions})")
        .delete()
        .await?;
    let failed_jobs =
        db::query!("DELETE FROM failed_jobs WHERE failed_at < now() - make_interval(days => {jobs})").delete().await?;
    // A deleted account whose row can't go fails the run, and so the heartbeat: the deletion is overdue
    let accounts = db::query!("DELETE FROM users WHERE purge_at <= now()").delete().await?;
    Ok(Pruned { email_bodies, emails, admin_audit, sessions, failed_jobs, accounts })
}
