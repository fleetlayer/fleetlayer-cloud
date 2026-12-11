//! The cell provisioner's answers, as the app reads them (`super`): a cell, its suspensions and a setup code, each
//! checked before the app records anything.

use serde_json::Value;

/// The states a plane's row can take from the provisioner's answer.
const STATES: &[&str] = &["creating", "ready", "failed", "suspended"];

/// The states of a cell that's going: deleted, or past that, being purged (hosted cells' sc-10772). Neither is a
/// plane row's state: under a live plane, each is a problem for the heartbeat.
pub(super) const GOING: &[&str] = &["deleted", "purging"];

/// The longest cell address the app records.
const MAX_ADDRESS: usize = 255;

/// A cell, as the provisioner reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub state: String,
    pub address: Option<String>,
    /// The plane's ID, once its owner's app has set it up.
    pub plane_id: Option<String>,
    /// The cell runs and waits for its owner's app.
    pub waiting_for_owner: bool,
    /// The owner has made the plane's root.
    pub has_root: bool,
    /// The owner signed rules of their own: until then the plane runs on the built-in ones.
    pub own_policy: bool,
    /// The plane's own public address (`https://<name>.<zone>`), which nodes join and the owner's apps open; none
    /// until it runs, and when the cluster serves it without TLS.
    pub api_url: Option<String>,
    /// Where services send the plane's webhooks, publicly (`https://…`).
    pub hooks_url: Option<String>,
    /// The cell's view-only dashboard, publicly (`https://…`).
    pub dashboard_url: Option<String>,
}

/// A cell's suspensions, as the provisioner answered a suspend or resume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suspension {
    /// Why it's suspended, sorted; empty when it runs.
    pub reasons: Vec<String>,
    /// When the provisioner may delete its data (RFC 3339), while it's suspended.
    pub purge_at: Option<String>,
}

/// What the provisioner said to a request for a new setup code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupCode {
    /// The new code, which the cell takes within about a minute.
    New(String),
    /// The plane is set up: a new code would make nothing (409).
    SetUp,
    /// The provisioner doesn't know the cell (404).
    Unknown,
}

/// A public address as the provisioner reports them: `https://`, a lowercase host (and port), and an optional path of
/// plain characters, at most [`MAX_ADDRESS`] long. Nothing that could be markup or another scheme.
fn is_public_url(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("https://") else { return false };
    let (host, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
    s.len() <= MAX_ADDRESS
        && !host.is_empty()
        && !host.starts_with(['.', '-', ':'])
        && host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-.:".contains(&b))
        && path.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~/".contains(&b))
}

/// A plane ID as the plane makes them: `fk_` (a plane its owner's app set up, which every hosted one is: the kit mode
/// is bound into the ID, fleetlayer sc-10929) or `fp_` (set up by hand), then 26 base32 letters.
fn is_plane_id(s: &str) -> bool {
    s.len() == 29
        && (s.starts_with("fk_") || s.starts_with("fp_"))
        && s[3..].bytes().all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b))
}

/// A setup code as the provisioner makes them: `frs_h_` (hosted, sc-10901) or, before that, `frs_`, then 32 base32
/// letters (20 bytes).
pub(super) fn is_setup_code(s: &str) -> bool {
    let rest = s.strip_prefix("frs_h_").or_else(|| s.strip_prefix("frs_")).unwrap_or_default();
    rest.len() == 32 && rest.bytes().all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b))
}

impl Cell {
    /// The cell in the provisioner's answer about cell `name`, checked: the right name, a known state, and an address
    /// that's a bounded host and port.
    pub(super) fn of(name: &str, body: &Value) -> laravel::Result<Self> {
        if body["name"].as_str() != Some(name) {
            return Err(laravel::Error::msg(format!("the provisioner answered about another cell than {name}")));
        }
        let state = body["state"].as_str().unwrap_or_default();
        if !GOING.contains(&state) && !STATES.contains(&state) {
            return Err(laravel::Error::msg(format!("the provisioner gave cell {name} an unknown state")));
        }
        let address = body["address"].as_str();
        let valid = |a: &str| {
            !a.is_empty()
                && a.len() <= MAX_ADDRESS
                && a.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-.:".contains(&b))
        };
        if address.is_some_and(|a| !valid(a)) {
            return Err(laravel::Error::msg(format!("the provisioner gave cell {name} an address that isn't one")));
        }
        let plane_id = match &body["plane_id"] {
            Value::Null => None,
            Value::String(id) if is_plane_id(id) => Some(id.clone()),
            _ => {
                return Err(laravel::Error::msg(format!("the provisioner gave cell {name} a plane ID that isn't one")));
            }
        };
        let url = |field: &str| match &body[field] {
            Value::Null => Ok(None),
            Value::String(u) if is_public_url(u) => Ok(Some(u.clone())),
            _ => Err(laravel::Error::msg(format!(
                "the provisioner gave cell {name} a {field} that isn't an https address"
            ))),
        };
        let (api_url, hooks_url, dashboard_url) = (url("api_url")?, url("hooks_url")?, url("dashboard_url")?);
        Ok(Self {
            state: state.to_string(),
            address: address.map(str::to_string),
            plane_id,
            waiting_for_owner: body["waiting_for"].as_str() == Some("owner"),
            has_root: body["plane_root"].as_bool() == Some(true),
            own_policy: body["plane_policy"].as_bool() == Some(true),
            api_url,
            hooks_url,
            dashboard_url,
        })
    }
}
