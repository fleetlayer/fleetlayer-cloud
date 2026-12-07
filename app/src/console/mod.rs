//! The schedule (`schedule:work`): the waitlist's hourly prune here; the email outbox,
//! the sign-up notices and the device-code prune beside their code. Each run pushes its result to a heartbeat, so a
//! task that failed or stopped running alerts. From VisualCI (Apache-2.0, changed: the tasks).

use laravel::schedule::{self, Schedule};

// The heartbeat every scheduled task pushes to (`crate::heartbeat`).
pub use crate::heartbeat;
pub mod billing_owner;
pub mod staff;

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.call(prune_waitlist).name("waitlist-prune").hourly().without_overlapping().on_one_runner();
}

/// [`crate::waitlist::prune`], then [`crate::retention::prune`], with one heartbeat
/// (`FLEETLAYER_WAITLIST_PRUNE_HEARTBEAT_URL` and `_TOKEN`) that fails when either does.
async fn prune_waitlist() -> laravel::Result<()> {
    let outcome = match crate::waitlist::prune().await {
        Ok(pruned) => crate::retention::prune().await.map(|kept| (pruned, kept)),
        Err(e) => Err(e),
    };
    match &outcome {
        Ok((pruned, kept)) => tracing::info!(?pruned, ?kept, "waitlist and old records pruned"),
        Err(e) => tracing::error!(error = %e, "pruning the waitlist or old records failed"),
    }
    heartbeat::push(heartbeat::Heartbeat::WaitlistPrune, outcome.as_ref().map(|_| ()).map_err(ToString::to_string))
        .await;
    outcome.map(|_| ())
}
