//! The team hears about each piece of feedback once, by email to `FLEETLAYER_TEAM_EMAIL` (sc-10884): an agent's
//! report through the API and the app's "What do you need from Fleetlayer?" alike. [`FeedbackReceived`] queues the job
//! at once and the schedule runs it every minute, so anything stored and never emailed goes out on the next run. A
//! request sent before its sender's sign-up email waits for that email, which carries it
//! (`crate::auth::me::queue_signups`) and marks it sent. `/status` counts feedback that has waited too long.

use laravel::db;
use laravel::event::{Event, listener};
use laravel::queue::{Queueable, job};
use laravel::schedule::{self, Schedule};

use crate::config::{HostUrls, Team};
use crate::events::FeedbackReceived;
use crate::notify::{self, Kind, To};

/// How long feedback may wait for the team's email before `/status` counts it: the job runs every minute, and a
/// request waits for its sign-up's email (`crate::auth::me::WAIT_MINUTES`).
pub const STALE_MINUTES: i64 = 30;

/// One piece of feedback, as the team's email shows it.
pub struct Item {
    pub kind: String,
    pub title: String,
    pub description: String,
    /// `Name <address>`, when a person sent it and still has an account.
    pub from: Option<String>,
    pub account: String,
    pub channel: String,
    pub client: Option<String>,
    pub source: String,
    /// The optional fields an agent's report carries, by label.
    pub details: Vec<(&'static str, String)>,
}

/// The email's subject and text.
#[must_use]
pub fn email(item: &Item, app_url: &str) -> (String, String) {
    let title: String = item.title.chars().take(100).collect();
    let subject = format!("Fleetlayer {}: {title}", item.kind);
    let mut lines = vec![format!("{} ({}): {}", item.kind, item.source, item.title)];
    lines.push(format!("From: {}", item.from.as_deref().unwrap_or("no account")));
    let client = item.client.as_deref().map(|c| format!(", {c}")).unwrap_or_default();
    lines.push(format!("Sent through: {}{client} (account {})", item.channel, item.account));
    for (label, value) in &item.details {
        lines.push(format!("{label}: {value}"));
    }
    lines.push(String::new());
    lines.push(item.description.clone());
    lines.push(String::new());
    let reply = if item.from.is_some() { " Replying to this email reaches them." } else { "" };
    lines.push(format!("All feedback: {}/staff/feedback.{reply}", app_url.trim_end_matches('/')));
    (subject, lines.join("\n"))
}

/// Queue the team's email about every piece of feedback not yet emailed, up to 20 a run, and mark each one sent. The
/// dedupe key makes a second run's copy a no-op. Returns how many were queued.
///
/// # Errors
/// On a database error.
pub async fn queue_feedback(team: &Team, app_url: &str) -> laravel::Result<usize> {
    let rows = db::query!(
        "SELECT f.id, f.kind, f.title, f.description, f.impact, f.task, f.tool, f.error, f.suggestion, f.category, \
           f.source, f.channel, f.client, f.account, u.name, u.email \
         FROM feedback f LEFT JOIN users u ON u.id = f.user_id AND u.deleted_at IS NULL \
         WHERE f.notified_at IS NULL \
           AND NOT (f.kind = 'request' AND u.id IS NOT NULL AND u.signup_notified_at IS NULL) \
         ORDER BY f.id LIMIT 20"
    )
    .select()
    .await?;
    let mut queued = 0;
    for r in rows {
        let id: i64 = r.try_get("id")?;
        let name: Option<String> = r.try_get("name")?;
        let address: Option<String> = r.try_get("email")?;
        let mut details = Vec::new();
        for (label, column) in [
            ("Impact", "impact"),
            ("Task", "task"),
            ("Tool", "tool"),
            ("Error", "error"),
            ("Suggestion", "suggestion"),
            ("Category", "category"),
        ] {
            if let Some(v) = r.try_get::<Option<String>>(column)?.filter(|v| !v.trim().is_empty()) {
                details.push((label, v));
            }
        }
        let item = Item {
            kind: r.try_get("kind")?,
            title: r.try_get("title")?,
            description: r.try_get("description")?,
            from: address.as_ref().map(|a| format!("{} <{a}>", name.as_deref().unwrap_or_default())),
            account: r.try_get("account")?,
            channel: r.try_get("channel")?,
            client: r.try_get("client")?,
            source: r.try_get("source")?,
            details,
        };
        let (subject, text) = email(&item, app_url);
        let kind = Kind::Feedback { subject, text, reply_to: address };
        notify::queue(&kind, To::Address(team.email.clone()), None, &format!("feedback:{id}")).await?;
        db::query!("UPDATE feedback SET notified_at = now() WHERE id = {id}").update().await?;
        queued += 1;
    }
    Ok(queued)
}

/// Queue the team's feedback emails.
#[derive(Queueable, Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct NotifyFeedback;

#[job]
impl NotifyFeedback {
    async fn handle(
        self,
        team: laravel::config::Section<Team>,
        app: laravel::config::Section<HostUrls>,
    ) -> laravel::Result<()> {
        let queued = queue_feedback(&team, app.app_url()).await?;
        if queued > 0 {
            tracing::info!(queued, "feedback emailed to the team");
        }
        Ok(())
    }
}

/// Feedback arrived: email the team now rather than at the next minute.
#[listener]
pub async fn feedback_received(_event: Event<FeedbackReceived>) -> laravel::Result<()> {
    NotifyFeedback.dispatch().await?;
    Ok(())
}

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.job(NotifyFeedback).every_minute().without_overlapping();
}
