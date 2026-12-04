use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

/// A row of `waitlist`: someone waiting for hosted Fleetlayer (`crate::waitlist`).
#[model(table = "waitlist")]
pub struct WaitlistEntry {
    pub id: i64,
    pub pid: Uuid,
    pub email: String,
    pub use_case: Option<String>,
    pub note: Option<String>,
    pub handle: Option<String>,
    pub source: String,
    pub github_login: Option<String>,
    #[serde(skip)]
    pub token_hash: String,
    pub confirmations_sent: i32,
    pub confirmation_sent_at: Option<Timestamp>,
    pub confirmed_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
