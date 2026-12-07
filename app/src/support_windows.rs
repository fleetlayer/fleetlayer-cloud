//! Support access windows (sc-10773), the provisioner's side as the app calls it. A window lets one staff member read a
//! plane's metadata for up to an hour, once an owner's device has approved it in the phone app. The plane does all the
//! checking: the staff member signs the ask (and a close) on their own machine with a key the support CA certified
//! (`fleetlayer support ask --print`), and the app only relays what they signed. Nothing the app holds can open a
//! window or act in one.
//!
//! The contract, agreed with the cells side (examples in `tests/provisioner-contract/`, `support-window-*` and
//! `error-support-*`):
//!
//! - `POST /v1/cells/{name}/support-windows` `{certificate, ask}`: 202 and the window; 409 `{error, window}` while
//!   another is open or waiting; 400 with the plane's reason for refusing; 404 for an unknown cell, or while support
//!   windows are off.
//! - `GET /v1/cells/{name}/support-windows`: `{windows}`, newest first. `GET …/{id}`: the window, 404 if unknown.
//! - `POST …/{id}/close` `{close}` (signed) or `{}` (unsigned, recorded by the plane as such): 200 and the window.
//!
//! Every answer's window is the same object, checked here before anything shows it ([`Window::of`]).

use serde::Serialize;
use serde_json::Value;

use crate::cells::Provisioner;

/// A window's states.
const STATES: &[&str] = &["waiting", "open", "denied", "expired", "closed"];

/// Who can close a window, as the plane records it.
const CLOSERS: &[&str] = &["owner", "staff", "unsigned"];

/// The longest window, in minutes (the plane's own cap).
pub const MAX_MINUTES: u64 = 60;

/// The most of a refusal's text that reaches staff.
const MAX_ERROR: usize = 300;

/// A support window, as the plane answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Window {
    pub id: String,
    pub state: String,
    /// Who decides it, while it waits: an owner in the app, or nobody yet (no owner has a device that can approve).
    pub decides: Option<String>,
    /// The staff member's user pid in this app, from their certificate.
    pub staff: String,
    pub staff_name: String,
    /// The certificate is a support agent's, not a person's.
    pub agent: bool,
    pub key_fingerprint: String,
    pub ticket: String,
    pub reason: String,
    pub minutes: u64,
    pub asked_at: String,
    /// When an owner approved or denied it; null while it waits, or when it expired with nobody deciding.
    pub decided_at: Option<String>,
    pub opened_at: Option<String>,
    pub ends_at: Option<String>,
    pub closed_at: Option<String>,
    pub closed_by: Option<String>,
}

/// What the plane said, through the provisioner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer<T> {
    Ok(T),
    /// A 4xx: its status, the plane's or the provisioner's words, and the window it names (a 409's).
    Refused {
        status: u16,
        error: String,
        window: Option<Box<Window>>,
    },
}

/// A window ID as the plane makes them: `sw_` and 26 base32 letters (128 random bits).
#[must_use]
pub fn is_window_id(s: &str) -> bool {
    s.strip_prefix("sw_")
        .is_some_and(|r| r.len() == 26 && r.bytes().all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b)))
}

/// Text that's at most `max` characters and has no control characters.
fn plain(v: &Value, max: usize) -> Option<String> {
    v.as_str().filter(|s| s.chars().count() <= max && !s.chars().any(char::is_control)).map(str::to_string)
}

/// An RFC 3339 time, or null.
fn time(v: &Value) -> Result<Option<String>, ()> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) if s.parse::<laravel::time::Timestamp>().is_ok() => Ok(Some(s.clone())),
        _ => Err(()),
    }
}

/// One of `allowed`, or null.
fn one_of(v: &Value, allowed: &[&str]) -> Result<Option<String>, ()> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) if allowed.contains(&s.as_str()) => Ok(Some(s.clone())),
        _ => Err(()),
    }
}

impl Window {
    /// The window in an answer, checked: a window ID, a known state, a staff pid, bounded plain text and real times.
    ///
    /// # Errors
    /// When any field isn't what the contract says.
    pub fn of(v: &Value) -> laravel::Result<Self> {
        let bad = |field: &str| laravel::Error::msg(format!("the plane's support window has a bad {field}"));
        let id = v["id"].as_str().filter(|id| is_window_id(id)).ok_or_else(|| bad("id"))?.to_string();
        let state = one_of(&v["state"], STATES).ok().flatten().ok_or_else(|| bad("state"))?;
        let staff = v["staff"]
            .as_str()
            .filter(|s| laravel::str::Uuid::parse_str(s).is_ok())
            .ok_or_else(|| bad("staff"))?
            .to_string();
        let decides = match &v["decides"] {
            Value::Null => None,
            d => Some(plain(d, 200).ok_or_else(|| bad("decides"))?),
        };
        let minutes = v["minutes"].as_u64().filter(|m| (1..=MAX_MINUTES).contains(m)).ok_or_else(|| bad("minutes"))?;
        Ok(Self {
            id,
            state,
            decides,
            staff,
            staff_name: plain(&v["staff_name"], 100).ok_or_else(|| bad("staff_name"))?,
            agent: v["agent"].as_bool().ok_or_else(|| bad("agent"))?,
            key_fingerprint: plain(&v["key_fingerprint"], 120).ok_or_else(|| bad("key_fingerprint"))?,
            ticket: plain(&v["ticket"], 100).ok_or_else(|| bad("ticket"))?,
            reason: plain(&v["reason"], 500).ok_or_else(|| bad("reason"))?,
            minutes,
            asked_at: time(&v["asked_at"]).ok().flatten().ok_or_else(|| bad("asked_at"))?,
            decided_at: time(&v["decided_at"]).map_err(|()| bad("decided_at"))?,
            opened_at: time(&v["opened_at"]).map_err(|()| bad("opened_at"))?,
            ends_at: time(&v["ends_at"]).map_err(|()| bad("ends_at"))?,
            closed_at: time(&v["closed_at"]).map_err(|()| bad("closed_at"))?,
            closed_by: one_of(&v["closed_by"], CLOSERS).map_err(|()| bad("closed_by"))?,
        })
    }
}

/// A 4xx answer's words, cut to [`MAX_ERROR`] characters with control characters left out.
fn error_text(body: &Value) -> String {
    let text = body["error"].as_str().unwrap_or("refused");
    text.chars().filter(|c| !c.is_control()).take(MAX_ERROR).collect()
}

/// Read an answer with `read` when it's a 2xx; a refusal when it's a 4xx; an error otherwise.
fn answer<T>(
    what: &str,
    status: u16,
    body: &Value,
    read: impl FnOnce(&Value) -> laravel::Result<T>,
) -> laravel::Result<Answer<T>> {
    match status {
        200..300 => read(body).map(Answer::Ok),
        400..500 => {
            let window = match &body["window"] {
                Value::Null => None,
                w => Some(Box::new(Window::of(w)?)),
            };
            Ok(Answer::Refused { status, error: error_text(body), window })
        }
        _ => Err(laravel::Error::msg(format!("the provisioner's answer to {what}: HTTP {status}"))),
    }
}

impl Provisioner {
    /// Relay a staff member's signed ask (`{certificate, ask}`, serialised once by the caller, whose hash it records) for
    /// a window on cell `name`.
    ///
    /// # Errors
    /// When the provisioner can't be reached, fails, or answers with something that isn't a window.
    pub async fn support_ask(&self, name: &str, body: Vec<u8>) -> laravel::Result<Answer<Window>> {
        let (status, answered) = self.send_bytes("POST", &format!("/v1/cells/{name}/support-windows"), body).await?;
        answer("a support window's ask", status, &answered, Window::of)
    }

    /// Cell `name`'s windows, newest first.
    ///
    /// # Errors
    /// As [`Self::support_ask`].
    pub async fn support_windows(&self, name: &str) -> laravel::Result<Answer<Vec<Window>>> {
        let (status, body) = self.send_bytes("GET", &format!("/v1/cells/{name}/support-windows"), Vec::new()).await?;
        answer("the support windows", status, &body, |b| {
            b["windows"].as_array().ok_or_else(|| laravel::Error::msg("no windows"))?.iter().map(Window::of).collect()
        })
    }

    /// Window `id` on cell `name`.
    ///
    /// # Errors
    /// As [`Self::support_ask`], and for an `id` that isn't a window ID.
    pub async fn support_window(&self, name: &str, id: &str) -> laravel::Result<Answer<Window>> {
        let path = Self::window_path(name, id)?;
        let (status, body) = self.send_bytes("GET", &path, Vec::new()).await?;
        answer("a support window", status, &body, Window::of)
    }

    /// Close window `id` on cell `name` with `body`, the staff member's signed close (`{close}`) or `{}` for an unsigned
    /// one, serialised once by the caller.
    ///
    /// # Errors
    /// As [`Self::support_window`].
    pub async fn support_close(&self, name: &str, id: &str, body: Vec<u8>) -> laravel::Result<Answer<Window>> {
        let path = format!("{}/close", Self::window_path(name, id)?);
        let (status, answered) = self.send_bytes("POST", &path, body).await?;
        answer("a support window's close", status, &answered, Window::of)
    }

    fn window_path(name: &str, id: &str) -> laravel::Result<String> {
        if !is_window_id(id) {
            return Err(laravel::Error::msg("not a support window's ID"));
        }
        Ok(format!("/v1/cells/{name}/support-windows/{id}"))
    }
}
