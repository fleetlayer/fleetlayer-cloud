//! The trial's emails (sc-9503): an organization with no plan hears that its trial ends in [`ENDING_DAYS`] days, and
//! that it's over. Only while the plans can be bought (`Stripe::can_sell`): telling someone to choose a plan they
//! can't buy helps nobody, so production, with no Stripe keys yet, sends none.
//!
//! The hourly run queues each email once per organization and trial end (the outbox's dedupe key), to the billing
//! contact. An organization made after its trial ended (a person's trial is theirs, `crate::billing`) never had one,
//! so it hears nothing. Its heartbeat (`FLEETLAYER_TRIAL_NOTICES_HEARTBEAT_URL`) fails when the run fails or an
//! organization that's due has no email queued.

use laravel::db;
use laravel::schedule::{self, Schedule};

use crate::heartbeat;
use crate::notify::{self, Kind, To};

/// How many days ahead the trial's end is announced.
pub const ENDING_DAYS: i32 = 3;

/// How long after the trial's end its "over" email still goes (a run missed for a while still sends it; an older
/// trial isn't news).
pub const ENDED_DAYS: i32 = 3;

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.call(scheduled).name("trial-notices").hourly().without_overlapping().on_one_runner();
}

/// The scheduled run: [`run`] while the plans can be bought, and its heartbeat either way.
///
/// # Errors
/// On a database error.
pub async fn scheduled() -> laravel::Result<()> {
    let config = laravel::config();
    let sellable = config.section::<crate::config::Config>().stripe.can_sell();
    let outcome = if sellable { run().await } else { Ok(Vec::new()) };
    let health = match &outcome {
        Ok(missing) if missing.is_empty() => Ok(()),
        Ok(missing) => Err(format!("trial emails not queued for organizations {}", missing.join(", "))),
        Err(e) => Err(e.to_string()),
    };
    if let Err(e) = &health {
        tracing::error!(error = %e, "trial notices");
    }
    heartbeat::push(heartbeat::Heartbeat::TrialNotices, health).await;
    outcome.map(|_| ())
}

/// The email due for an organization, if any: its kind and dedupe key.
struct Due {
    org_id: i64,
    kind: Kind,
    key: String,
}

/// Organizations whose trial email is due now: no plan (not Staff, no live subscription), a trial that started after
/// the organization did, ending within [`ENDING_DAYS`] or over within [`ENDED_DAYS`].
async fn due() -> laravel::Result<Vec<Due>> {
    let rows = db::query!(
        "SELECT id, trial_ends_at > now() AS ending, \
           (trial_ends_at AT TIME ZONE 'UTC')::date - (now() AT TIME ZONE 'UTC')::date AS days, \
           to_char(trial_ends_at AT TIME ZONE 'UTC', 'FMDD FMMonth YYYY') AS ends, \
           to_char(trial_ends_at AT TIME ZONE 'UTC', 'YYYY-MM-DD') AS ends_day \
         FROM organizations \
         WHERE plan <> 'staff' AND created_at < trial_ends_at \
           AND NOT (stripe_subscription_id IS NOT NULL \
                    AND subscription_status IN ('active', 'trialing', 'past_due', 'unpaid')) \
           AND trial_ends_at > now() - make_interval(days => {ENDED_DAYS}) \
           AND trial_ends_at <= now() + make_interval(days => {ENDING_DAYS}) \
         ORDER BY id"
    )
    .select()
    .await?;
    rows.iter()
        .map(|r| {
            let org_id: i64 = r.try_get("id")?;
            let day: String = r.try_get("ends_day")?;
            let due = if r.try_get::<bool>("ending")? {
                let days = i64::from(r.try_get::<i32>("days")?);
                let kind = Kind::TrialEnding { days, ends: r.try_get("ends")? };
                Due { org_id, kind, key: format!("trial_ending:{org_id}:{day}") }
            } else {
                Due { org_id, kind: Kind::TrialEnded, key: format!("trial_ended:{org_id}:{day}") }
            };
            Ok(due)
        })
        .collect()
}

/// One run: queue every email that's due (each once), then check each has a row. Returns the organizations whose
/// email isn't in the outbox (nobody to send it to, which an organization with an admin never is).
///
/// # Errors
/// On a database error.
pub async fn run() -> laravel::Result<Vec<String>> {
    let mut missing = Vec::new();
    for due in due().await? {
        notify::queue(&due.kind, To::Billing(due.org_id), None, &due.key).await?;
        let prefix = format!("{}:%", due.key);
        let queued: Option<i64> =
            db::query!("SELECT id FROM emails WHERE dedupe_key LIKE {prefix} LIMIT 1").scalar().await?;
        if queued.is_none() {
            missing.push(due.org_id.to_string());
        }
    }
    Ok(missing)
}
