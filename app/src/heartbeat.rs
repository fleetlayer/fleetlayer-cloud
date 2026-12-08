//! Scheduled work pushes its result to a Gatus external endpoint when one is configured (each job's
//! `FLEETLAYER_<JOB>_HEARTBEAT_URL` and `_TOKEN`, [`crate::config::Heartbeats`]), so a run that failed, or no run at
//! all, alerts. From VisualCI (Apache-2.0, changed: the jobs).

use laravel::http::client;

use envschema::Settings;

/// Each scheduled job pushes its result to a [Gatus](https://gatus.io) external endpoint, so a run that failed, or no
/// run at all, alerts. Each pair is the endpoint's URL and its token; a job without a URL pushes nothing.
#[derive(Clone, Settings)]
#[settings(title = "Heartbeats")]
pub struct Heartbeats {
    /// Email delivery (the worker, every five minutes).
    #[env("FLEETLAYER_EMAILS_HEARTBEAT_URL")]
    pub emails_url: Option<String>,
    /// Email delivery's token.
    #[env("FLEETLAYER_EMAILS_HEARTBEAT_TOKEN", secret)]
    pub emails_token: Option<String>,
    /// Sign-up notices to the team.
    #[env("FLEETLAYER_SIGNUPS_HEARTBEAT_URL")]
    pub signups_url: Option<String>,
    /// Sign-up notices' token.
    #[env("FLEETLAYER_SIGNUPS_HEARTBEAT_TOKEN", secret)]
    pub signups_token: Option<String>,
    /// Pruning expired device sign-ins.
    #[env("FLEETLAYER_DEVICE_PRUNE_HEARTBEAT_URL")]
    pub device_prune_url: Option<String>,
    /// Device sign-in pruning's token.
    #[env("FLEETLAYER_DEVICE_PRUNE_HEARTBEAT_TOKEN", secret)]
    pub device_prune_token: Option<String>,
    /// The waitlist's hourly prune: unconfirmed sign-ups after a week, and old rate-limit records.
    #[env("FLEETLAYER_WAITLIST_PRUNE_HEARTBEAT_URL")]
    pub waitlist_prune_url: Option<String>,
    /// The waitlist prune's token.
    #[env("FLEETLAYER_WAITLIST_PRUNE_HEARTBEAT_TOKEN", secret)]
    pub waitlist_prune_token: Option<String>,
    /// Hosted planes' cells: asking the provisioner for each plane asked for, and following it until it runs (every
    /// minute). It fails while a plane waits too long.
    #[env("FLEETLAYER_CELLS_HEARTBEAT_URL")]
    pub cells_url: Option<String>,
    /// The cells job's token.
    #[env("FLEETLAYER_CELLS_HEARTBEAT_TOKEN", secret)]
    pub cells_token: Option<String>,
    /// The trial's emails (hourly): that it ends in three days, and that it's over. It fails when one that's due
    /// wasn't queued.
    #[env("FLEETLAYER_TRIAL_NOTICES_HEARTBEAT_URL")]
    pub trial_notices_url: Option<String>,
    /// The trial emails' token.
    #[env("FLEETLAYER_TRIAL_NOTICES_HEARTBEAT_TOKEN", secret)]
    pub trial_notices_token: Option<String>,
    /// Lapsed organizations' planes (hourly): the emails, suspending and resuming. It fails when a step that's due
    /// didn't happen (the provisioner refused or couldn't be reached, or an email wasn't queued).
    #[env("FLEETLAYER_PLANE_LAPSES_HEARTBEAT_URL")]
    pub plane_lapses_url: Option<String>,
    /// The plane lapses job's token.
    #[env("FLEETLAYER_PLANE_LAPSES_HEARTBEAT_TOKEN", secret)]
    pub plane_lapses_token: Option<String>,
    /// The plan's seats (every minute): each subscription's quantity following its organization's member count. It
    /// fails when Stripe refused a change or couldn't be reached.
    #[env("FLEETLAYER_SEATS_HEARTBEAT_URL")]
    pub seats_url: Option<String>,
    /// The seats job's token.
    #[env("FLEETLAYER_SEATS_HEARTBEAT_TOKEN", secret)]
    pub seats_token: Option<String>,
}

/// The jobs that push a heartbeat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heartbeat {
    Emails,
    SignUps,
    DevicePrune,
    WaitlistPrune,
    Cells,
    TrialNotices,
    PlaneLapses,
    Seats,
}

impl Heartbeats {
    /// A job's endpoint and token.
    #[must_use]
    pub fn of(&self, heartbeat: Heartbeat) -> (Option<&str>, Option<&str>) {
        let (url, token) = match heartbeat {
            Heartbeat::Emails => (&self.emails_url, &self.emails_token),
            Heartbeat::SignUps => (&self.signups_url, &self.signups_token),
            Heartbeat::DevicePrune => (&self.device_prune_url, &self.device_prune_token),
            Heartbeat::WaitlistPrune => (&self.waitlist_prune_url, &self.waitlist_prune_token),
            Heartbeat::Cells => (&self.cells_url, &self.cells_token),
            Heartbeat::TrialNotices => (&self.trial_notices_url, &self.trial_notices_token),
            Heartbeat::PlaneLapses => (&self.plane_lapses_url, &self.plane_lapses_token),
            Heartbeat::Seats => (&self.seats_url, &self.seats_token),
        };
        (url.as_deref(), token.as_deref())
    }
}

/// Push a run's result. A failed push only logs: Gatus alerts on the missing heartbeat instead.
pub async fn push(heartbeat: Heartbeat, result: Result<(), String>) {
    let config = laravel::config();
    let (url, token) = config.section::<Heartbeats>().of(heartbeat);
    let Some(url) = url.map(str::to_string) else { return };
    let token = token.unwrap_or_default().to_string();
    let (success, error) = match result {
        Ok(()) => ("true", String::new()),
        Err(e) => ("false", e),
    };
    let sent = client::post(url).token(token).query([("success", success), ("error", error.as_str())]).await;
    match sent {
        Ok(response) if response.successful() => {}
        Ok(response) => tracing::warn!(?heartbeat, status = %response.status(), "heartbeat refused"),
        Err(e) => tracing::warn!(?heartbeat, error = %e, "heartbeat failed"),
    }
}
