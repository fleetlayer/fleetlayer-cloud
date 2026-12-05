//! Error reports to Sentry, only when `FLEETLAYER_SENTRY_DSN` is set: production's web, worker and scheduler have it,
//! development and tests never do, and without it nothing here does anything. Sentry gets:
//!
//! - every `ERROR` log event. Laravel Rust logs each failure (a `5xx`, a panic in a handler, which it catches and
//!   reports as an error) at `ERROR` under `laravel::errors`, so a failed request reaches Sentry with its type,
//!   location and causes; so do failed jobs and scheduled tasks, which log their errors;
//! - a panic anywhere else (a spawned task, a thread), with its stack trace, from Sentry's panic hook;
//! - `WARN` events, only as breadcrumbs on the next error.
//!
//! Nothing personal goes with them: `send_default_pii` stays off, request and user data are dropped, and
//! `before_send` scrubs every string of email addresses, query strings, credentials in URLs and anything that looks
//! like a token, and drops fields named after headers, cookies, addresses or secrets. No performance tracing, so no
//! trace headers go to other hosts. At most one event a minute per kind per process. Follows Talira's reporting
//! (its `server/src/reporting.rs`).

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use envschema::Settings;
use regex::Regex;
use sentry::Hub;
use sentry::protocol::{Breadcrumb, Context, Event, Level, Value};
use tracing::Metadata;

/// The variable that turns reports on ([`Reporting`] documents it).
pub const DSN_VARIABLE: &str = "FLEETLAYER_SENTRY_DSN";

/// Error reports to [Sentry](https://sentry.io): failed requests, failed jobs and tasks, and panics, scrubbed of
/// personal data and secrets, at most one a minute of each kind (`app/src/reporting.rs`). Read at startup, before
/// everything else; `sentry:test` sends a test event.
#[derive(Clone, Settings)]
#[settings(title = "Error reports")]
pub struct Reporting {
    /// The Sentry project's DSN. Unset, nothing is sent.
    #[env("FLEETLAYER_SENTRY_DSN", secret)]
    pub sentry_dsn: Option<String>,
}

/// The longest string an event keeps: Sentry cuts at about 8 KB anyway.
const MAX_STRING_CHARS: usize = 4_000;

/// One event a minute per kind (`kind_of`) per process: a failure on every request sends one.
const THROTTLE: Duration = Duration::from_secs(60);

/// Kinds remembered for the throttle, before the map is cleared.
const MAX_KINDS: usize = 1_000;

/// Starts Sentry when `FLEETLAYER_SENTRY_DSN` is set, first thing in `main`, so its panic hook is in place before
/// Laravel Rust wraps it. Keep the guard until the process ends: dropping it sends what's queued (up to 2 seconds). A
/// DSN that doesn't parse is printed and reports stay off, rather than stopping the server.
#[must_use]
pub fn init() -> Option<sentry::ClientInitGuard> {
    let dsn = std::env::var(DSN_VARIABLE).ok().filter(|d| !d.trim().is_empty())?;
    let dsn: sentry::types::Dsn = match dsn.trim().parse() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{DSN_VARIABLE} isn't a valid DSN ({e}): error reports to Sentry are off");
            return None;
        }
    };
    Some(sentry::init(options(dsn)))
}

fn options(dsn: sentry::types::Dsn) -> sentry::ClientOptions {
    let commit = crate::http::status::COMMIT;
    // ClientOptions is non-exhaustive: set its fields one by one.
    let mut o = sentry::ClientOptions::default();
    o.dsn = Some(dsn);
    o.release = (commit != "dev").then(|| Cow::Owned(commit.to_string()));
    o.environment = Some(Cow::Owned(environment()));
    o.send_default_pii = false;
    o.attach_stacktrace = false;
    o.max_breadcrumbs = 20;
    o.in_app_include = vec!["app", "fleetlayer_cloud"];
    o.before_send = Some(Arc::new(before_send));
    o.before_breadcrumb = Some(Arc::new(|mut b: Breadcrumb| {
        scrub_breadcrumb(&mut b);
        Some(b)
    }));
    o
}

/// Laravel's environment (`APP_ENV`, which the image sets to `production`).
fn environment() -> String {
    std::env::var("APP_ENV").ok().filter(|e| !e.is_empty()).unwrap_or_else(|| "production".to_string())
}

/// Sentry is on in this process.
#[must_use]
pub fn enabled() -> bool {
    Hub::current().client().is_some_and(|c| c.is_enabled())
}

/// The tracing layers `configure` adds beside Laravel's log channels when Sentry is on: an event for each `ERROR`, a
/// breadcrumb for each `WARN`.
#[must_use]
pub fn tracing_layers<S>() -> impl tracing_subscriber::Layer<S>
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    use sentry::integrations::tracing::{BreadcrumbLayer, ErrorLayer};
    use tracing_subscriber::Layer;
    use tracing_subscriber::filter::filter_fn;

    ErrorLayer::new()
        .with_filter(filter_fn(|m| is_level(m, tracing::Level::ERROR)))
        .and_then(BreadcrumbLayer::new().with_filter(filter_fn(|m| is_level(m, tracing::Level::WARN))))
}

fn is_level(m: &Metadata<'_>, level: tracing::Level) -> bool {
    m.is_event() && *m.level() == level
}

/// Sends a test event (`sentry:test`), returning its ID, or `None` with Sentry off.
#[must_use]
pub fn capture_test() -> Option<sentry::types::Uuid> {
    if !enabled() {
        return None;
    }
    let id = sentry::with_scope(
        |scope| scope.set_tag("test", "true"),
        || sentry::capture_message("Sentry test event from sentry:test", Level::Error),
    );
    Some(id)
}

/// Scrubs an event and drops it when its kind was sent less than a minute ago.
fn before_send(mut event: Event<'static>) -> Option<Event<'static>> {
    scrub_event(&mut event);
    if throttled(&kind_of(&event), Instant::now()) {
        return None;
    }
    Some(event)
}

/// What the throttle counts as one kind: the exception's type and value, or the message, or the logger.
fn kind_of(event: &Event<'_>) -> String {
    let kind = event
        .exception
        .values
        .first()
        .map(|e| format!("{}: {}", e.ty, e.value.as_deref().unwrap_or_default()))
        .or_else(|| event.message.clone())
        .or_else(|| event.logentry.as_ref().map(|l| l.message.clone()))
        .unwrap_or_else(|| event.logger.clone().unwrap_or_default());
    kind.chars().take(300).collect()
}

static SENT: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn throttled(kind: &str, now: Instant) -> bool {
    let mut sent = SENT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(at) = sent.get(kind)
        && now.duration_since(*at) < THROTTLE
    {
        return true;
    }
    if sent.len() >= MAX_KINDS {
        sent.clear();
    }
    sent.insert(kind.to_string(), now);
    false
}

/// Keys whose values never go to Sentry, whatever they hold.
fn dropped_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    let whole = |name: &str| k == name || k.ends_with(&format!("_{name}")) || k.ends_with(&format!(".{name}"));
    [
        "user_agent",
        "user-agent",
        "cookie",
        "authorization",
        "header",
        "query",
        "token",
        "password",
        "secret",
        "body",
        "email",
        "addr",
        "forwarded",
    ]
    .iter()
    .any(|d| k.contains(d))
        || whole("ip")
        || whole("key")
}

fn scrub_event(event: &mut Event<'_>) {
    event.request = None;
    event.user = None;
    event.server_name = None;
    for s in [event.message.as_mut(), event.culprit.as_mut(), event.transaction.as_mut()].into_iter().flatten() {
        *s = scrub(s);
    }
    if let Some(l) = event.logentry.as_mut() {
        l.message = scrub(&l.message);
        l.params.iter_mut().for_each(scrub_value);
    }
    for e in &mut event.exception.values {
        if let Some(v) = e.value.as_mut() {
            *v = scrub(v);
        }
    }
    event.tags.retain(|k, _| !dropped_key(k));
    for v in event.tags.values_mut() {
        *v = scrub(v);
    }
    event.extra.retain(|k, _| !dropped_key(k));
    event.extra.values_mut().for_each(scrub_value);
    for c in event.contexts.values_mut() {
        if let Context::Other(map) = c {
            map.retain(|k, _| !dropped_key(k));
            map.values_mut().for_each(scrub_value);
        }
    }
    for b in &mut event.breadcrumbs.values {
        scrub_breadcrumb(b);
    }
}

fn scrub_breadcrumb(b: &mut Breadcrumb) {
    if let Some(m) = b.message.as_mut() {
        *m = scrub(m);
    }
    b.data.retain(|k, _| !dropped_key(k));
    b.data.values_mut().for_each(scrub_value);
}

fn scrub_value(v: &mut Value) {
    match v {
        Value::String(s) => *s = scrub(s),
        Value::Array(items) => items.iter_mut().for_each(scrub_value),
        Value::Object(map) => {
            map.retain(|k, _| !dropped_key(k));
            map.values_mut().for_each(scrub_value);
        }
        _ => {}
    }
}

/// Credentials in a URL (`postgres://fleetlayer:secret@db`).
static URL_CREDENTIALS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([a-z][a-z0-9+.-]{0,20}://)[^\s/@:]{1,200}:[^\s/@]{1,500}@").expect("valid"));
/// Email addresses.
static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[A-Za-z0-9._%+-]{1,64}@[A-Za-z0-9-]{1,63}(?:\.[A-Za-z0-9-]{1,63}){1,8}").expect("valid")
});
/// A query string after a URL or a path: where tokens and search text travel.
static QUERY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"([A-Za-z0-9/_.\-]{1,2000})\?[^\s"'<>]{1,4000}"#).expect("valid"));
/// A bearer or basic credential after its scheme.
static AUTH_SCHEME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(bearer|basic|token)\s+[A-Za-z0-9._~+/=-]{8,}").expect("valid"));
/// Anything shaped like a token or key: a run of 32 or more token characters with letters and digits both (ULIDs and
/// UUIDs are shorter, or broken by dashes; file paths and snake_case names have no digits or are broken by `/`).
static LONG_TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9_+=]{32,}").expect("valid"));

/// A string as Sentry may see it: cut, then without credentials, email addresses, query strings or tokens.
#[must_use]
pub fn scrub(text: &str) -> String {
    let cut: String = text.chars().take(MAX_STRING_CHARS).collect();
    let out = URL_CREDENTIALS.replace_all(&cut, "$1[removed]@");
    let out = EMAIL.replace_all(&out, "[email]");
    let out = QUERY.replace_all(&out, "$1?[removed]");
    let out = AUTH_SCHEME.replace_all(&out, "$1 [removed]");
    LONG_TOKEN
        .replace_all(&out, |c: &regex::Captures<'_>| {
            let run = &c[0];
            if run.bytes().any(|b| b.is_ascii_digit()) && run.bytes().any(|b| b.is_ascii_alphabetic()) {
                "[removed]".to_string()
            } else {
                run.to_string()
            }
        })
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_lose_what_could_identify_someone_or_unlock_something() {
        let token = format!("flt_{}", "a1".repeat(24));
        let cases = [
            (format!("Bearer {token} refused"), "Bearer [removed] refused".to_string()),
            ("no account for ann@example.com".into(), "no account for [email]".into()),
            (
                "GET https://app.fleetlayer.ai/auth/link?code=abc failed".into(),
                "GET https://app.fleetlayer.ai/auth/link?[removed] failed".into(),
            ),
            ("connect postgres://fleetlayer:secret@db:5432/x".into(), "connect postgres://[removed]@db:5432/x".into()),
            (format!("signature {token} didn't match"), "signature [removed] didn't match".into()),
            ("job 01JF8X3Q2W4E5R6T7Y8U9I0OPA failed".into(), "job 01JF8X3Q2W4E5R6T7Y8U9I0OPA failed".into()),
            (
                "pool timed out while waiting for an open connection".into(),
                "pool timed out while waiting for an open connection".into(),
            ),
            (
                "at app/src/http/waitlist_confirmation_controller_for_staff.rs:12".into(),
                "at app/src/http/waitlist_confirmation_controller_for_staff.rs:12".into(),
            ),
        ];
        for (text, want) in cases {
            assert_eq!(scrub(&text), want, "{text}");
        }
        assert!(scrub(&"x y".repeat(10_000)).chars().count() <= MAX_STRING_CHARS);
    }

    #[test]
    fn fields_named_after_secrets_and_addresses_are_dropped_and_others_kept() {
        for k in ["cookie", "http.user_agent", "client_ip", "ip", "api_key", "remote_addr", "x_forwarded_for", "email"]
        {
            assert!(dropped_key(k), "{k}");
        }
        for k in ["description", "zip", "pipeline", "location", "type", "causes", "monkey", "status"] {
            assert!(!dropped_key(k), "{k}");
        }
    }

    #[test]
    fn events_lose_request_data_addresses_and_secrets() {
        let mut extra = sentry::protocol::Map::new();
        extra.insert("http.user_agent".into(), Value::String("curl/8".into()));
        extra.insert("client_ip".into(), Value::String("203.0.113.9".into()));
        extra.insert("error".into(), Value::String("sent to bob@example.org".into()));
        let mut fields = sentry::protocol::Map::new();
        fields.insert("cookie".into(), Value::String("session=abc".into()));
        fields.insert("path".into(), Value::String("/waitlist?mine=1".into()));
        let mut contexts = sentry::protocol::Map::new();
        contexts.insert("Rust Tracing Fields".to_string(), Context::Other(fields));
        let mut event = Event {
            message: Some("failed for carol@example.net".into()),
            request: Some(sentry::protocol::Request {
                url: "https://app.fleetlayer.ai/x?y=1".parse().ok(),
                ..Default::default()
            }),
            user: Some(sentry::protocol::User { email: Some("dan@example.com".into()), ..Default::default() }),
            extra,
            contexts,
            ..Default::default()
        };
        scrub_event(&mut event);
        assert!(event.request.is_none() && event.user.is_none());
        assert_eq!(event.message.as_deref(), Some("failed for [email]"));
        assert!(!event.extra.contains_key("http.user_agent") && !event.extra.contains_key("client_ip"));
        assert_eq!(event.extra["error"], Value::String("sent to [email]".into()));
        let Context::Other(fields) = &event.contexts["Rust Tracing Fields"] else { panic!("other context") };
        assert!(!fields.contains_key("cookie"));
        assert_eq!(fields["path"], Value::String("/waitlist?[removed]".into()));
    }

    #[test]
    fn one_event_a_minute_per_kind() {
        let now = Instant::now();
        let kind = format!("throttle test {now:?}");
        assert!(!throttled(&kind, now));
        assert!(throttled(&kind, now + Duration::from_secs(59)));
        assert!(!throttled(&format!("{kind} other"), now + Duration::from_secs(1)));
        assert!(!throttled(&kind, now + Duration::from_secs(61)));
    }

    #[test]
    fn off_without_a_dsn() {
        // Tests never set FLEETLAYER_SENTRY_DSN: nothing is sent, and the test command says so.
        assert!(init().is_none());
        assert!(!enabled());
        assert!(capture_test().is_none());
    }

    #[test]
    fn the_client_sends_nothing_personal_and_each_kind_once_a_minute() {
        let dsn: sentry::types::Dsn = "https://public@sentry.invalid/1".parse().expect("a DSN");
        let o = options(dsn);
        assert!(!o.send_default_pii && !o.attach_stacktrace);
        assert_eq!(o.release, None, "a build without BUILD_SHA names no release");
        assert!(o.environment.is_some());

        let send = o.before_send.expect("before_send");
        let event = |text: &str| Event { message: Some(text.to_string()), ..Default::default() };
        let text = format!("refused for eve@example.com at {:?}", Instant::now());
        let sent = send(event(&text)).expect("the first of its kind is sent");
        assert!(sent.message.as_deref().is_some_and(|m| m.starts_with("refused for [email]")));
        assert!(send(event(&text)).is_none(), "the same kind again within a minute is dropped");

        let crumb = (o.before_breadcrumb.expect("before_breadcrumb"))(Breadcrumb {
            message: Some("retrying for fay@example.com".into()),
            ..Default::default()
        })
        .expect("breadcrumbs are kept");
        assert_eq!(crumb.message.as_deref(), Some("retrying for [email]"));
    }

    #[test]
    fn a_kind_is_the_exception_or_the_message_or_the_logger() {
        let mut exception = Event::default();
        exception.exception.values.push(sentry::protocol::Exception {
            ty: "Panic".into(),
            value: Some("index out of bounds".into()),
            ..Default::default()
        });
        assert_eq!(kind_of(&exception), "Panic: index out of bounds");
        let logged = Event {
            logentry: Some(sentry::protocol::LogEntry { message: "job failed".into(), params: vec![] }),
            ..Default::default()
        };
        assert_eq!(kind_of(&logged), "job failed");
        let bare = Event { logger: Some("laravel::errors".into()), ..Default::default() };
        assert_eq!(kind_of(&bare), "laravel::errors");
        let long = Event { message: Some("x".repeat(1_000)), ..Default::default() };
        assert_eq!(kind_of(&long).chars().count(), 300);
    }

    #[test]
    fn the_layers_take_errors_as_events_and_warnings_as_breadcrumbs() {
        use tracing_subscriber::layer::SubscriberExt;
        // With no client the layers send nothing; this runs their filters over every level.
        let subscriber = tracing_subscriber::registry().with(tracing_layers());
        tracing::subscriber::with_default(subscriber, || {
            tracing::error!(target: "laravel::errors", "a failure");
            tracing::warn!("a warning");
            tracing::info!("routine");
        });
    }
}
