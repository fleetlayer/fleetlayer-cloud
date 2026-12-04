//! The schedule (`schedule:work`): the credit override reminders and the waitlist's hourly prune here; the email outbox,
//! the sign-up notices and the device-code prune beside their code. Each run pushes its result to a heartbeat, so a
//! task that failed or stopped running alerts. From VisualCI (Apache-2.0, changed: the tasks).

use laravel::schedule::{self, Schedule};

// The heartbeat every scheduled task pushes to (`crate::heartbeat`).
pub use crate::heartbeat;
pub mod credits;
pub mod staff;

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.command("credits:override-reminders").daily_at("06:00").without_overlapping().on_one_runner();
    schedule.call(prune_waitlist).name("waitlist-prune").hourly().without_overlapping().on_one_runner();
}

/// [`crate::waitlist::prune`], with its heartbeat (`FLEETLAYER_WAITLIST_PRUNE_HEARTBEAT_URL` and `_TOKEN`).
async fn prune_waitlist() -> laravel::Result<()> {
    let outcome = crate::waitlist::prune().await;
    match &outcome {
        Ok(pruned) => tracing::info!(?pruned, "waitlist pruned"),
        Err(e) => tracing::error!(error = %e, "pruning the waitlist failed"),
    }
    heartbeat::push(heartbeat::Heartbeat::WaitlistPrune, outcome.as_ref().map(|_| ()).map_err(ToString::to_string))
        .await;
    outcome.map(|_| ())
}
