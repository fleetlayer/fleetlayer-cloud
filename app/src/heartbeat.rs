//! Scheduled work pushes its result to a Gatus external endpoint when one is configured (each job's
//! `FLEETLAYER_<JOB>_HEARTBEAT_URL` and `_TOKEN`, [`crate::config::Heartbeats`]), so a run that failed, or no run at
//! all, alerts. From VisualCI (Apache-2.0, changed: the jobs).

use laravel::http::client;

use crate::config::Heartbeats;

/// The jobs that push a heartbeat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heartbeat {
    Emails,
    SignUps,
    DevicePrune,
    CreditOverrides,
    WaitlistPrune,
}

impl Heartbeats {
    /// A job's endpoint and token.
    #[must_use]
    pub fn of(&self, heartbeat: Heartbeat) -> (Option<&str>, Option<&str>) {
        let (url, token) = match heartbeat {
            Heartbeat::Emails => (&self.emails_url, &self.emails_token),
            Heartbeat::SignUps => (&self.signups_url, &self.signups_token),
            Heartbeat::DevicePrune => (&self.device_prune_url, &self.device_prune_token),
            Heartbeat::CreditOverrides => (&self.credit_overrides_url, &self.credit_overrides_token),
            Heartbeat::WaitlistPrune => (&self.waitlist_prune_url, &self.waitlist_prune_token),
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
