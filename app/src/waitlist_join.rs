//! Joining the waitlist in one step from fleetlayer.ai's homepage: `POST /waitlist/join`, on the app host.
//!
//! - **The request:** an email address, who it's for (`audience`: `own`, `team` or nothing) and the hidden `website`
//!   field. As JSON from the page's script, or as an ordinary form post (urlencoded, the same fields) when there's no
//!   script.
//! - **The answer never says who's on the list:** a 202 for every well-formed address, new, waiting or confirmed. A
//!   waiting address gets its confirmation email ([`crate::waitlist::record`]); a confirmed one gets a short "you're
//!   already on the list" email ([`Kind::WaitlistAlready`]) with fresh links, which replace the old ones. Both count
//!   against the same per-address limit as a confirmation: [`crate::waitlist::MAX_CONFIRMATIONS`] emails, ten minutes
//!   apart. A filled-in `website` field gets a 202 and nothing is kept or sent. A malformed address is a 422 and too
//!   many tries from one network a 429, each with a `message` to show. A form post gets the same outcomes as a 303
//!   back to the page (`?waitlist=sent|invalid|busy#waitlist`).
//! - **Cross-origin:** CORS for the origins in `FLEETLAYER_WAITLIST_ORIGINS` alone, without credentials. A request from
//!   any other origin is refused; one with no `Origin` (not a browser) is treated as a form post would be.
//! - **No CSRF token:** a page on another site can't hold one, so this route is outside the `web` group (no session,
//!   no cookie set, no request-forgery check). A forged post can only ask for an email to an address, and double
//!   opt-in and the rate limits are what protect against that: nothing joins until the address's owner confirms.
//! - **The survey** (how they run their agents, a handle) comes after confirming, on the confirmed page
//!   ([`crate::waitlist_pages`]).

use std::net::IpAddr;

use axum::http::HeaderMap;
use axum::http::header::{CONTENT_TYPE, ORIGIN};
use laravel::config::Section;
use laravel::db;
use laravel::http::{Next, Request, Response, middleware};
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::config::HostUrls;
use crate::models::token_hash;
use crate::notify::{self, Kind, To};
use crate::waitlist::{JOINS_PER_ADDRESS_10_MIN, JOINS_PER_ADDRESS_DAY, Join, MAX_CONFIRMATIONS, keyed_hash};

const BAD_ADDRESS: &str = "That address doesn't look right.";
const NO_ADDRESS: &str = "Enter your email address.";
const TOO_MANY: &str = "We've had a lot of sign-ups from your network just now. Try again in a few minutes.";
const SENT: &str = "Check your inbox: we've sent you a link to confirm your address.";
const WRONG_ORIGIN: &str = "This form can't be sent from here.";

/// Who may post to `POST /waitlist/join` from another origin.
#[derive(Clone, envschema::Settings)]
#[settings(title = "Waitlist")]
pub struct WaitlistOrigins {
    /// The origins of the pages that post to `POST /waitlist/join` (fleetlayer.ai's homepage form), comma-separated,
    /// each a scheme and host with no path. Outside production one may end in `:*` for any port, for a dev server
    /// (`http://10.5.7.37:*`). In production each must be `https://` with a public host name: never `localhost` or a
    /// private network's address. Unset, no other origin may post.
    #[env("FLEETLAYER_WAITLIST_ORIGINS", example = "https://fleetlayer.ai")]
    pub origins: Option<Vec<String>>,
}

impl WaitlistOrigins {
    fn listed(&self) -> impl Iterator<Item = &str> {
        self.origins.iter().flatten().map(|o| o.trim().trim_end_matches('/')).filter(|o| !o.is_empty())
    }

    /// Whether `origin` may post: listed exactly, or under a listed `scheme://host:*` with a port.
    #[must_use]
    pub fn allows(&self, origin: &str) -> bool {
        self.listed().any(|allowed| {
            allowed == origin
                || allowed.strip_suffix(":*").is_some_and(|base| {
                    origin
                        .strip_prefix(base)
                        .and_then(|rest| rest.strip_prefix(':'))
                        .is_some_and(|port| (1..=5).contains(&port.len()) && port.chars().all(|c| c.is_ascii_digit()))
                })
        })
    }

    /// At boot: each origin is a scheme and host with no path, and in production `https://`, with no wildcard and a
    /// public host name.
    ///
    /// # Errors
    /// The origins that break those rules.
    pub fn check(&self, production: bool) -> laravel::Result<()> {
        let bad: Vec<String> = self
            .listed()
            .filter_map(|origin| problem(origin, production).map(|why| format!("{origin} ({why})")))
            .collect();
        if bad.is_empty() {
            return Ok(());
        }
        Err(laravel::Error::msg(format!("FLEETLAYER_WAITLIST_ORIGINS: {}", bad.join("; "))))
    }
}

/// What's wrong with an allowed origin, if anything.
fn problem(origin: &str, production: bool) -> Option<&'static str> {
    let Some((scheme, host)) = origin.split_once("://") else { return Some("it needs a scheme, such as https://") };
    if !matches!(scheme, "http" | "https") || host.is_empty() || host.contains(['/', '?', '#', '@']) {
        return Some("an origin is a scheme and a host, with no path");
    }
    if !production {
        return None;
    }
    if scheme != "https" {
        return Some("production allows only https");
    }
    if host.contains('*') {
        return Some("production allows no wildcard");
    }
    let name = host.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map_or(host, |(h, _)| h);
    local(name.trim_start_matches('[').trim_end_matches(']')).then_some("production allows no local or private host")
}

/// Whether a host name or address is this machine's or a private network's.
fn local(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    match name.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified(),
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || (ip.segments()[0] & 0xfe00) == 0xfc00
                || ip.is_unicast_link_local()
        }
        Err(_) => {
            !name.contains('.')
                || [".localhost", ".local", ".lan", ".home", ".internal", ".home.arpa"]
                    .iter()
                    .any(|s| name.ends_with(s))
        }
    }
}

pub fn routes(route: &mut Router) {
    route.post("/waitlist/join", join).middleware(guard);
    route.options("/waitlist/join", preflight);
}

/// A network address as the rate limits count it: an IPv4 address whole, an IPv6 address by its /64 (one site's, which
/// can hand out as many addresses as it likes). `POST /waitlist`, `POST /waitlist/join` and the emailed sign-in link
/// all key on it (sc-12240).
pub(crate) fn network(ip: std::net::IpAddr) -> String {
    match ip {
        std::net::IpAddr::V4(v4) => v4.to_string(),
        std::net::IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => {
                let s = v6.segments();
                format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
        },
    }
}

/// Count a try from `address` (an HMAC of the network address), unless it's over [`JOINS_PER_ADDRESS_10_MIN`] in ten
/// minutes or [`JOINS_PER_ADDRESS_DAY`] in a day. Returns whether it's over. A database error lets the try through.
pub(crate) async fn over_limit(address: &str) -> bool {
    let counts = db::query!(
        "SELECT count(*) FILTER (WHERE created_at > now() - interval '10 minutes') AS recent, count(*) AS today \
         FROM waitlist_attempts WHERE address_hash = {address} AND created_at > now() - interval '1 day'"
    )
    .select_one()
    .await;
    match counts {
        Ok(Some(row)) => {
            let recent: i64 = row.try_get("recent").unwrap_or(0);
            let today: i64 = row.try_get("today").unwrap_or(0);
            if recent >= JOINS_PER_ADDRESS_10_MIN || today >= JOINS_PER_ADDRESS_DAY {
                return true;
            }
        }
        Ok(None) => {}
        // Open on a database error, which suits a waitlist; at error, so the alerting sees the limit is off
        Err(e) => tracing::error!(error = %e, "waitlist rate limit: letting the try through"),
    }
    if let Err(e) = db::query!("INSERT INTO waitlist_attempts (address_hash) VALUES ({address})").insert().await {
        tracing::error!(error = %e, "recording a waitlist try");
    }
    false
}

/// How a request wants its answer, and from where it came.
struct Caller {
    json: bool,
    /// The request's `Origin`, when it's one that's allowed.
    origin: Option<String>,
    /// An `Origin` that isn't allowed.
    refused: bool,
}

impl Caller {
    fn new(content_type: Option<&str>, origin: Option<&str>, origins: &WaitlistOrigins) -> Self {
        let json = content_type.is_some_and(|v| v.trim_start().to_ascii_lowercase().starts_with("application/json"));
        let refused = origin.is_some_and(|o| !origins.allows(o));
        Self { json, origin: origin.filter(|_| !refused).map(str::to_string), refused }
    }

    fn of(headers: &HeaderMap, origins: &WaitlistOrigins) -> Self {
        let get = |name| headers.get(name).and_then(|v: &axum::http::HeaderValue| v.to_str().ok());
        Self::new(get(CONTENT_TYPE), get(ORIGIN), origins)
    }

    /// The answer: JSON with a `message`, or for a form post a 303 back to the page that sent it (or the site).
    fn answer(&self, status: u16, outcome: &str, message: &str, hosts: &HostUrls) -> Response {
        let response = if self.json || self.refused {
            Response::new(Json(json!({ "message": message }))).with_status(status)
        } else {
            let page = self.origin.clone().unwrap_or_else(|| match hosts.site() {
                "" => "https://fleetlayer.ai".to_string(),
                s => s.to_string(),
            });
            Response::new("").with_status(303).with_header("location", format!("{page}/?waitlist={outcome}#waitlist"))
        };
        let response = if status == 429 { response.with_header("retry-after", "600") } else { response };
        cors(response.with_header("cache-control", "no-store"), self.origin.as_deref())
    }
}

fn cors(response: Response, origin: Option<&str>) -> Response {
    let response = response.with_header("vary", "Origin");
    match origin {
        Some(origin) => response.with_header("access-control-allow-origin", origin.to_string()),
        None => response,
    }
}

/// `OPTIONS /waitlist/join`: the browser's preflight for the JSON post, answered for an allowed origin alone.
pub async fn preflight(origins: Section<WaitlistOrigins>, headers: HeaderMap) -> Response {
    let caller = Caller::of(&headers, &origins);
    let response = Response::new("").with_status(204);
    match caller.origin.as_deref() {
        Some(origin) => cors(response, Some(origin))
            .with_header("access-control-allow-methods", "POST")
            .with_header("access-control-allow-headers", "content-type")
            .with_header("access-control-max-age", "600"),
        None => cors(response, None),
    }
}

/// Route middleware for `POST /waitlist/join`: a refused origin and too many tries from one network stop here.
#[middleware]
pub async fn guard(request: Request, next: Next) -> Response {
    let address = keyed_hash(&network(request.ip()));
    let config = laravel::config();
    let (origins, hosts) = (config.section::<WaitlistOrigins>(), config.section::<HostUrls>());
    let caller = Caller::new(request.header(CONTENT_TYPE), request.header(ORIGIN), origins);
    if caller.refused {
        return caller.answer(403, "refused", WRONG_ORIGIN, hosts);
    }
    if over_limit(&address).await {
        return caller.answer(429, "busy", TOO_MANY, hosts);
    }
    next.run(request).await
}

#[laravel::input]
#[validate(anyone)]
pub struct OneStepInput {
    email: Option<Value>,
    audience: Option<Value>,
    website: Option<Value>,
}

/// `POST /waitlist/join`.
pub async fn join(
    hosts: Section<HostUrls>,
    origins: Section<WaitlistOrigins>,
    headers: HeaderMap,
    Valid(p): Valid<OneStepInput>,
) -> laravel::Result<Response> {
    let caller = Caller::of(&headers, &origins);
    let text = |v: &Option<Value>| v.as_ref().and_then(Value::as_str).map(str::to_string);
    if text(&p.website).is_some_and(|w| !w.trim().is_empty()) {
        tracing::info!("waitlist: a filled-in honeypot, dropped");
        return Ok(caller.answer(202, "sent", SENT, &hosts));
    }
    let email = text(&p.email);
    let join = match Join::parse(email.as_deref(), text(&p.audience).as_deref(), None, None) {
        Ok(join) => join,
        Err(_) if email.as_deref().is_none_or(|e| e.trim().is_empty()) => {
            return Ok(caller.answer(422, "invalid", NO_ADDRESS, &hosts));
        }
        Err(_) => return Ok(caller.answer(422, "invalid", BAD_ADDRESS, &hosts)),
    };
    if !crate::waitlist::record(&join, hosts.app_url()).await? {
        already(&join.email, hosts.app_url()).await?;
    }
    Ok(caller.answer(202, "sent", SENT, &hosts))
}

/// A confirmed address asked to join again: tell it so, with fresh links (the old ones stop working), when the
/// per-address limit allows. Returns whether the email was queued.
///
/// # Errors
/// On a database error.
pub async fn already(email: &str, app_url: &str) -> laravel::Result<bool> {
    let token = laravel::str::random(40);
    let (hash, max, email) = (token_hash(&token), MAX_CONFIRMATIONS, email.to_lowercase());
    let row = db::query!(
        "UPDATE waitlist SET token_hash = {hash}, confirmations_sent = confirmations_sent + 1, \
           confirmation_sent_at = now(), updated_at = now() \
         WHERE lower(email) = {email} AND confirmed_at IS NOT NULL AND confirmations_sent < {max} \
           AND (confirmation_sent_at IS NULL OR confirmation_sent_at < now() - interval '10 minutes') \
         RETURNING id, confirmations_sent"
    )
    .select_one()
    .await?;
    let Some(row) = row else { return Ok(false) };
    let (id, sends): (i64, i32) = (row.try_get("id")?, row.try_get("confirmations_sent")?);
    let base = app_url.trim_end_matches('/');
    let kind = Kind::WaitlistAlready {
        about_url: format!("{base}/waitlist/confirm?t={token}"),
        leave_url: format!("{base}/waitlist/leave?t={token}"),
    };
    notify::queue(&kind, To::Address(email), None, &format!("waitlist_already:{id}:{sends}")).await?;
    Ok(true)
}

/// The staff page's weeks: how many joined each of the last twelve weeks and how many of those confirmed, newest
/// first, from the counts kept apart from the list (`waitlist_weeks`).
///
/// # Errors
/// On a database error.
pub async fn weeks() -> laravel::Result<Value> {
    let rows = db::query!(
        "SELECT to_char(week, 'YYYY-MM-DD') AS week, submitted, confirmed FROM waitlist_weeks \
         WHERE week > (now() - interval '12 weeks')::date ORDER BY week DESC"
    )
    .select()
    .await?;
    let weeks: Vec<Value> = rows
        .iter()
        .map(|r| {
            Ok(json!({
                "week": r.try_get::<String>("week")?,
                "submitted": r.try_get::<i32>("submitted")?,
                "confirmed": r.try_get::<i32>("confirmed")?,
            }))
        })
        .collect::<laravel::Result<_>>()?;
    Ok(Value::Array(weeks))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origins(list: &[&str]) -> WaitlistOrigins {
        WaitlistOrigins { origins: Some(list.iter().map(|s| (*s).to_string()).collect()) }
    }

    #[test]
    fn only_listed_origins_are_allowed() {
        let o = origins(&["https://fleetlayer.ai/", "http://10.5.7.37:*"]);
        assert!(o.allows("https://fleetlayer.ai"));
        assert!(o.allows("http://10.5.7.37:5173"));
        for no in [
            "https://fleetlayer.ai.evil.example",
            "http://fleetlayer.ai",
            "http://10.5.7.37",
            "http://10.5.7.37:",
            "http://10.5.7.37:80a",
            "http://10.5.7.370:80",
            "null",
        ] {
            assert!(!o.allows(no), "{no}");
        }
        assert!(!WaitlistOrigins { origins: None }.allows("https://fleetlayer.ai"));
    }

    #[test]
    fn production_allows_only_public_https_origins() {
        assert!(origins(&["https://fleetlayer.ai", "https://www.fleetlayer.ai"]).check(true).is_ok());
        for bad in [
            "http://fleetlayer.ai",
            "https://*.fleetlayer.ai",
            "https://localhost:3000",
            "https://10.5.7.37",
            "https://192.168.1.2",
            "https://[::1]",
            "https://[fd00::1]",
            "https://box.home.arpa",
            "https://intranet",
            "https://fleetlayer.ai/path",
            "fleetlayer.ai",
        ] {
            assert!(origins(&[bad]).check(true).is_err(), "{bad}");
        }
        // Elsewhere, a dev server's LAN origin with any port
        assert!(origins(&["http://10.5.7.37:*", "http://localhost:5173"]).check(false).is_ok());
        assert!(origins(&["10.5.7.37"]).check(false).is_err());
    }
}
