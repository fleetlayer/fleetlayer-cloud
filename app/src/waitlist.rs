//! The waitlist for hosted Fleetlayer, at the app's front page (`app.fleetlayer.ai`).
//!
//! - **Joining** (`POST /waitlist`): an email address, and optionally who it's for (their own agents or their team's),
//!   how they run their agents today and a GitHub or X handle. It answers the same "check your inbox" page whatever happened, so
//!   the page never says whether an address is on the list.
//! - **Double opt-in:** the confirmation email ([`Kind::WaitlistConfirm`]) has a link to confirm and one to leave. Each
//!   link opens a page with a button that posts, so a mail scanner that follows links confirms or deletes nothing.
//!   Only the token's SHA-256 is kept; the outbox's copy of the email is cleared an hour after it's sent ([`prune`]).
//! - **Leaving** deletes the row and the emails sent to the address.
//! - **Bots:** a hidden field people never fill in (a filled one is thanked and dropped), and at most
//!   [`JOINS_PER_ADDRESS_10_MIN`] tries per network address in ten minutes and [`JOINS_PER_ADDRESS_DAY`] a day, counted
//!   by an HMAC of the address that's deleted after a day. A confirmation goes to one email address at most
//!   [`MAX_CONFIRMATIONS`] times, ten minutes apart.
//! - **Closed sign-ups:** someone new who signs in with GitHub or Google and isn't invited ([`crate::auth::beta`])
//!   joins with the provider's verified address, already confirmed ([`from_sign_in`]). Staff invite people from the
//!   list; joining takes them off it.
//! - **Staff:** the list (`GET /api/ui/staff/waitlist`, the staff page) and a CSV of it (`GET /staff/waitlist.csv`).
//!
//! The pages are plain HTML forms with no script, in fleetlayer.ai's colours, light or dark as the system is.

use std::fmt::Write as _;

use hmac::{Hmac, KeyInit, Mac};
use laravel::auth::{Auth, Authenticated};
use laravel::db;
use laravel::http::{Next, Request, Response, middleware};
use laravel::prelude::*;
use laravel::session::Session;
use serde_json::{Value, json};
use sha2::Sha256;

use crate::config::HostUrls;
use crate::forge::Identity;
use crate::models::{User, token_hash};
use crate::notify::{self, Kind, To};

/// Tries at joining per network address in ten minutes, and in a day.
pub const JOINS_PER_ADDRESS_10_MIN: i64 = 5;
pub const JOINS_PER_ADDRESS_DAY: i64 = 20;
/// Confirmation emails one address gets, at most, ten minutes apart.
pub const MAX_CONFIRMATIONS: i32 = 3;
/// How long an unconfirmed address is kept.
pub const UNCONFIRMED_DAYS: i32 = 7;
/// The hidden field only bots fill in.
const HONEYPOT: &str = "website";

pub fn routes(route: &mut Router) {
    route.get("/waitlist", page);
    route.post("/waitlist", join).middleware(limit_joins);
    route.get("/waitlist/sent", sent);
    route.get("/waitlist/confirm", confirm_page);
    route.post("/waitlist/confirm", confirm);
    route.get("/waitlist/leave", leave_page);
    route.post("/waitlist/leave", leave);
    route.get("/api/ui/staff/waitlist", staff_list);
    route.get("/staff/waitlist.csv", staff_csv);
}

/// `GET /`: the waitlist for someone signed out, the app for someone signed in.
pub async fn home(
    auth: Auth<User>,
    session: Session,
    Query(q): Query<PrefillQuery>,
    hosts: laravel::config::Section<HostUrls>,
    method: axum::http::Method,
    uri: axum::http::Uri,
    headers: axum::http::HeaderMap,
) -> laravel::Result<laravel::http::Response> {
    if auth.user().await?.is_some() {
        return crate::http::app_shell::app_shell(method, uri, headers, hosts, auth).await;
    }
    Ok(form_page(&session, &q, &hosts, None))
}

#[laravel::query]
pub struct PrefillQuery {
    email: Option<String>,
    #[serde(rename = "for")]
    use_case: Option<String>,
    handle: Option<String>,
}

/// `GET /waitlist`: the form, signed in or not.
pub async fn page(
    session: Session,
    Query(q): Query<PrefillQuery>,
    hosts: laravel::config::Section<HostUrls>,
) -> laravel::http::Response {
    form_page(&session, &q, &hosts, None)
}

/// The network address a join came from, as an HMAC (never the address itself).
#[derive(Clone, Debug)]
pub struct AddressHash(pub String);

/// An HMAC-SHA256 of `value` keyed with the app's key, hex.
pub(crate) fn keyed_hash(value: &str) -> String {
    let key = laravel::config().app.key.clone().unwrap_or_default();
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(format!("waitlist:{key}").as_bytes()) else {
        return token_hash(value);
    };
    mac.update(value.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Route middleware for `POST /waitlist`: each try is counted against its network address, and past the limits the
/// answer is a 429 page.
#[middleware]
pub async fn limit_joins(request: Request, next: Next) -> Response {
    let address = keyed_hash(&request.ip().to_string());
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
                return html_page(
                    "Too many tries",
                    "<h1>Too many tries</h1><p>We've had a lot of sign-ups from your network just now. Try again in a \
                     few minutes.</p>",
                )
                .with_status(429)
                .with_header("retry-after", "600");
            }
        }
        Ok(None) => {}
        Err(e) => tracing::warn!(error = %e, "waitlist rate limit"),
    }
    if let Err(e) = db::query!("INSERT INTO waitlist_attempts (address_hash) VALUES ({address})").insert().await {
        tracing::warn!(error = %e, "recording a waitlist try");
    }
    let mut http = request.into_http();
    http.extensions_mut().insert(AddressHash(address));
    next.run(Request::from_http(http)).await
}

#[laravel::input]
#[validate(anyone)]
pub struct JoinInput {
    email: Option<String>,
    #[serde(rename = "for")]
    use_case: Option<String>,
    note: Option<String>,
    handle: Option<String>,
    website: Option<String>,
}

/// What a join says, checked: the address lowercased, and each optional answer trimmed, or `None` when empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Join {
    pub email: String,
    pub use_case: Option<&'static str>,
    pub note: Option<String>,
    pub handle: Option<String>,
}

fn clean(value: Option<&str>, max: usize) -> Option<String> {
    let value: String = value?.chars().filter(|c| !c.is_control() || *c == '\n').collect();
    let value = value.trim();
    (!value.is_empty()).then(|| value.chars().take(max).collect())
}

/// Whether `email` looks like an address mail can reach: one `@`, something before it, a dot in the domain, no spaces,
/// at most 254 characters.
#[must_use]
pub fn valid_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else { return false };
    email.len() <= 254
        && !local.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !email.chars().any(|c| c.is_whitespace() || c.is_control() || c == '<' || c == '>' || c == '"')
}

impl Join {
    /// A join from the form, or the message to show above it.
    ///
    /// # Errors
    /// When the address is missing or doesn't look like one.
    pub fn parse(
        email: Option<&str>,
        use_case: Option<&str>,
        note: Option<&str>,
        handle: Option<&str>,
    ) -> Result<Self, &'static str> {
        let email = email.unwrap_or_default().trim().to_lowercase();
        if email.is_empty() {
            return Err("Enter your email address.");
        }
        if !valid_email(&email) {
            return Err("That doesn't look like an email address.");
        }
        let use_case = match use_case.map(str::trim) {
            Some("own") => Some("own"),
            Some("team") => Some("team"),
            _ => None,
        };
        Ok(Self { email, use_case, note: clean(note, 1000), handle: clean(handle, 100) })
    }
}

/// `POST /waitlist`: add the address (or update an unconfirmed one) and send the confirmation. A filled-in hidden field
/// is a bot's: it gets the same answer and nothing is kept.
pub async fn join(
    session: Session,
    hosts: laravel::config::Section<HostUrls>,
    Valid(p): Valid<JoinInput>,
) -> laravel::Result<laravel::http::Response> {
    if p.website.as_deref().is_some_and(|w| !w.trim().is_empty()) {
        tracing::info!("waitlist: a filled-in honeypot, dropped");
        return Ok(laravel::http::Response::new(Redirect::to("/waitlist/sent")));
    }
    let join = match Join::parse(p.email.as_deref(), p.use_case.as_deref(), p.note.as_deref(), p.handle.as_deref()) {
        Ok(join) => join,
        Err(message) => {
            let prefill =
                PrefillQuery { email: p.email.clone(), use_case: p.use_case.clone(), handle: p.handle.clone() };
            return Ok(form_page(&session, &prefill, &hosts, Some((message, p.note.as_deref()))).with_status(422));
        }
    };
    record(&join, hosts.app_url()).await?;
    Ok(laravel::http::Response::new(Redirect::to("/waitlist/sent")))
}

/// Add a join, or update the answers of an unconfirmed one with the same address, and send its confirmation when one
/// is due. A confirmed address is left as it is: anyone can type anyone's address. Returns whether a confirmation was
/// queued.
///
/// # Errors
/// On a database error.
pub async fn record(join: &Join, app_url: &str) -> laravel::Result<bool> {
    let (email, use_case, note, handle) = (join.email.clone(), join.use_case, join.note.clone(), join.handle.clone());
    let token = laravel::str::random(40);
    let hash = token_hash(&token);
    let pid = laravel::str::uuid7();
    let max = MAX_CONFIRMATIONS;
    // One statement, so two joins at once with the same address make one row. A confirmation is due when it's new, or
    // unconfirmed with fewer than MAX_CONFIRMATIONS sent and none in the last ten minutes: then the token is replaced
    // (the old link stops working) and the send counted.
    let row = db::query!(
        "WITH existing AS (SELECT id, confirmed_at, confirmations_sent, confirmation_sent_at FROM waitlist \
                           WHERE lower(email) = {email} FOR UPDATE), \
              due AS (SELECT id FROM existing WHERE confirmed_at IS NULL AND confirmations_sent < {max} \
                        AND (confirmation_sent_at IS NULL OR confirmation_sent_at < now() - interval '10 minutes')), \
              updated AS (UPDATE waitlist w SET \
                            use_case = COALESCE({use_case}, w.use_case), note = COALESCE({note}, w.note), \
                            handle = COALESCE({handle}, w.handle), \
                            token_hash = CASE WHEN w.id IN (SELECT id FROM due) THEN {hash} ELSE w.token_hash END, \
                            confirmations_sent = w.confirmations_sent + (w.id IN (SELECT id FROM due))::int, \
                            confirmation_sent_at = CASE WHEN w.id IN (SELECT id FROM due) THEN now() \
                                                   ELSE w.confirmation_sent_at END, \
                            updated_at = now() \
                          WHERE w.id IN (SELECT id FROM existing WHERE confirmed_at IS NULL) \
                          RETURNING w.id, (w.id IN (SELECT id FROM due)) AS send), \
              inserted AS (INSERT INTO waitlist (pid, email, use_case, note, handle, source, token_hash, \
                             confirmations_sent, confirmation_sent_at) \
                           SELECT {pid}::uuid, {email}, {use_case}, {note}, {handle}, 'form', {hash}, 1, now() \
                           WHERE NOT EXISTS (SELECT 1 FROM existing) \
                           ON CONFLICT DO NOTHING RETURNING id, true AS send) \
         SELECT id, send FROM updated UNION ALL SELECT id, send FROM inserted"
    )
    .select_one()
    .await?;
    let Some(row) = row else { return Ok(false) };
    let (id, send): (i64, bool) = (row.try_get("id")?, row.try_get("send")?);
    if !send {
        return Ok(false);
    }
    let sends: i32 = db::query!("SELECT confirmations_sent FROM waitlist WHERE id = {id}").scalar().await?.unwrap_or(1);
    let base = app_url.trim_end_matches('/');
    let kind = Kind::WaitlistConfirm {
        confirm_url: format!("{base}/waitlist/confirm?t={token}"),
        leave_url: format!("{base}/waitlist/leave?t={token}"),
    };
    notify::queue(&kind, To::Address(join.email.clone()), None, &format!("waitlist_confirm:{id}:{sends}")).await?;
    Ok(true)
}

/// Closed sign-ups: someone new and not invited signed in with GitHub or Google. Their verified address joins the
/// list, confirmed (the provider checked it), and they see the page that says so. With no verified address, they get
/// the form.
///
/// # Errors
/// On a database error.
pub async fn from_sign_in(id: &Identity, session: &Session) -> laravel::Result<laravel::http::Response> {
    let Some(email) = id.trusted_emails().first().cloned() else {
        let hosts = laravel::config().section::<HostUrls>().clone();
        let github = (id.forge == crate::forge::ForgeKind::Github).then(|| id.login.clone());
        let prefill = PrefillQuery { email: None, use_case: None, handle: github };
        return Ok(form_page(session, &prefill, &hosts, None));
    };
    // A GitHub login is a handle worth keeping; a Google account's "login" is its address, kept already
    let login = (id.forge == crate::forge::ForgeKind::Github).then(|| id.login.clone());
    let (source, hash, pid) = (id.forge.as_str(), token_hash(&laravel::str::random(40)), laravel::str::uuid7());
    db::query!(
        "INSERT INTO waitlist (pid, email, handle, source, github_login, token_hash, confirmed_at) \
         VALUES ({pid}::uuid, {email}, {login}, {source}, {login}, {hash}, now()) \
         ON CONFLICT ((lower(email))) DO UPDATE SET github_login = COALESCE(EXCLUDED.github_login, waitlist.github_login), \
           confirmed_at = COALESCE(waitlist.confirmed_at, now()), updated_at = now()"
    )
    .statement()
    .await?;
    Ok(html_page(
        "You're on the waitlist",
        &format!(
            "<h1>You're on the waitlist</h1><p>Sign-ups aren't open yet. We've put {} on the waitlist for hosted \
             Fleetlayer, and we'll email you when it opens.</p>",
            escape(&email)
        ),
    ))
}

/// `GET /waitlist/sent`.
pub async fn sent() -> laravel::http::Response {
    html_page(
        "Check your inbox",
        "<h1>Check your inbox</h1><p>We've sent you a link to confirm your address. It can take a minute to arrive, and \
         it might land in spam.</p><p class=\"muted\">Nothing there? Your address may already be on the list, or the \
         confirmation was sent a moment ago.</p>",
    )
}

#[laravel::query]
pub struct TokenQuery {
    t: Option<String>,
}

#[laravel::input]
#[validate(anyone)]
pub struct TokenInput {
    t: Option<String>,
}

/// The waitlist entry a link's token names: its ID and address.
async fn by_token(token: Option<&str>) -> laravel::Result<Option<(i64, String, bool)>> {
    let Some(token) = token.map(str::trim).filter(|t| !t.is_empty() && t.len() <= 100) else { return Ok(None) };
    let hash = token_hash(token);
    let row =
        db::query!("SELECT id, email, confirmed_at IS NOT NULL AS confirmed FROM waitlist WHERE token_hash = {hash}")
            .select_one()
            .await?;
    row.map(|r| Ok((r.try_get("id")?, r.try_get("email")?, r.try_get("confirmed")?))).transpose()
}

fn gone() -> laravel::http::Response {
    html_page(
        "This link doesn't work any more",
        "<h1>This link doesn't work any more</h1><p>The address was taken off the waitlist, a newer email replaced this \
         link, or nobody confirmed it within a week. You can <a href=\"/\">join again</a>.</p>",
    )
    .with_status(404)
}

/// A page with one button that posts the token back.
fn button_page(session: &Session, title: &str, intro: &str, action: &str, token: &str, label: &str) -> Response {
    html_page(
        title,
        &format!(
            "<h1>{title}</h1><p>{intro}</p><form method=\"post\" action=\"{action}\">{csrf}\
             <input type=\"hidden\" name=\"t\" value=\"{token}\"><button type=\"submit\" class=\"btn\">{label}</button>\
             </form>",
            title = escape(title),
            csrf = csrf(session),
            token = escape(token),
            label = escape(label),
        ),
    )
}

/// `GET /waitlist/confirm?t=…`: the button that confirms.
pub async fn confirm_page(session: Session, Query(q): Query<TokenQuery>) -> laravel::Result<laravel::http::Response> {
    let Some((_, email, confirmed)) = by_token(q.t.as_deref()).await? else { return Ok(gone()) };
    if confirmed {
        return Ok(confirmed_page(&email));
    }
    Ok(button_page(
        &session,
        "Confirm your address",
        &format!("Confirm {} for the hosted Fleetlayer waitlist.", escape(&email)),
        "/waitlist/confirm",
        q.t.as_deref().unwrap_or_default(),
        "Confirm",
    ))
}

fn confirmed_page(email: &str) -> laravel::http::Response {
    html_page(
        "You're on the waitlist",
        &format!(
            "<h1>You're on the waitlist</h1><p>Thanks: {} is confirmed. We'll email you when hosted Fleetlayer opens.</p>\
             <p class=\"muted\">The email we sent has a link to leave the waitlist whenever you like.</p>",
            escape(email)
        ),
    )
}

/// `POST /waitlist/confirm`.
pub async fn confirm(Valid(p): Valid<TokenInput>) -> laravel::Result<laravel::http::Response> {
    let Some((id, email, _)) = by_token(p.t.as_deref()).await? else { return Ok(gone()) };
    db::query!("UPDATE waitlist SET confirmed_at = COALESCE(confirmed_at, now()), updated_at = now() WHERE id = {id}")
        .update()
        .await?;
    Ok(confirmed_page(&email))
}

/// `GET /waitlist/leave?t=…`: the button that leaves.
pub async fn leave_page(session: Session, Query(q): Query<TokenQuery>) -> laravel::Result<laravel::http::Response> {
    let Some((_, email, _)) = by_token(q.t.as_deref()).await? else { return Ok(gone()) };
    Ok(button_page(
        &session,
        "Leave the waitlist",
        &format!(
            "This takes {} off the hosted Fleetlayer waitlist and deletes everything we keep about it.",
            escape(&email)
        ),
        "/waitlist/leave",
        q.t.as_deref().unwrap_or_default(),
        "Leave the waitlist",
    ))
}

/// `POST /waitlist/leave`: the row goes, and so do the emails sent to the address.
pub async fn leave(Valid(p): Valid<TokenInput>) -> laravel::Result<laravel::http::Response> {
    let Some((id, email, _)) = by_token(p.t.as_deref()).await? else { return Ok(gone()) };
    remove(id, &email).await?;
    Ok(html_page(
        "You've left the waitlist",
        "<h1>You've left the waitlist</h1><p>We've deleted your address and everything you told us. You won't hear \
         from us again.</p>",
    ))
}

/// Delete entry `id` and the waitlist emails sent to `email`.
///
/// # Errors
/// On a database error.
pub async fn remove(id: i64, email: &str) -> laravel::Result<()> {
    let email = email.to_lowercase();
    db::transaction(async |tx| {
        db::query!(tx, "DELETE FROM waitlist WHERE id = {id}").delete().await?;
        db::query!(tx, "DELETE FROM emails WHERE kind LIKE 'waitlist%' AND lower(recipient) = {email}")
            .delete()
            .await?;
        Ok(())
    })
    .await
}

/// What [`prune`] removed.
#[derive(Debug, Default)]
pub struct Pruned {
    pub unconfirmed: u64,
    pub attempts: u64,
    pub emails_cleared: u64,
    pub invites: crate::auth::beta::Pruned,
    pub sign_in_links: crate::auth::email_login::Pruned,
    /// Organization invitations nobody accepted, a week after they expired.
    pub org_invitations: u64,
}

/// The hourly prune (with its heartbeat, `console`): addresses nobody confirmed within [`UNCONFIRMED_DAYS`] go, and
/// their emails; rate-limit records go after a day; a sent confirmation's links are cleared from the outbox an hour
/// after it went. Beta invitations and sign-in links are pruned in the same run ([`crate::auth::beta::prune`],
/// [`crate::auth::email_login::prune`]), and so are expired organization invitations
/// ([`crate::auth::invitation_admin::prune`]), under the same heartbeat.
///
/// # Errors
/// On a database error.
pub async fn prune() -> laravel::Result<Pruned> {
    let days = UNCONFIRMED_DAYS;
    let stale: Vec<String> = db::query!(
        "DELETE FROM waitlist WHERE confirmed_at IS NULL AND created_at < now() - make_interval(days => {days}) \
         RETURNING lower(email)"
    )
    .select_as::<String>()
    .await?;
    for email in &stale {
        db::query!("DELETE FROM emails WHERE kind LIKE 'waitlist%' AND lower(recipient) = {email}").delete().await?;
    }
    let attempts =
        db::query!("DELETE FROM waitlist_attempts WHERE created_at < now() - interval '1 day'").delete().await?;
    let emails_cleared = db::query!(
        "UPDATE emails SET data = '{{}}'::jsonb, text_body = NULL, html_body = NULL, updated_at = now() \
         WHERE kind = 'waitlist_confirm' AND state = 'sent' AND sent_at < now() - interval '1 hour' \
           AND (data <> '{{}}'::jsonb OR text_body IS NOT NULL OR html_body IS NOT NULL)"
    )
    .update()
    .await?;
    let invites = crate::auth::beta::prune().await?;
    let sign_in_links = crate::auth::email_login::prune().await?;
    let org_invitations = crate::auth::invitation_admin::prune().await?;
    Ok(Pruned { unconfirmed: stale.len() as u64, attempts, emails_cleared, invites, sign_in_links, org_invitations })
}

/// The waitlist, newest first, as staff see it.
async fn entries(limit: i64) -> laravel::Result<Vec<Value>> {
    let rows = db::query!(
        "SELECT json_build_object('id', w.pid, 'email', w.email, 'use_case', w.use_case, 'note', w.note, \
           'handle', w.handle, 'source', w.source, 'github_login', w.github_login, 'invited_to', w.invited_to, \
           'created_at', to_char(w.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), \
           'confirmed_at', to_char(w.confirmed_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), \
           'invited_at', to_char(b.sent_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), \
           'invite_expires_at', to_char(b.expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'))::text AS j \
         FROM waitlist w LEFT JOIN beta_invites b ON lower(b.email) = lower(w.email) AND b.accepted_at IS NULL \
         ORDER BY w.id DESC LIMIT {limit}"
    )
    .select()
    .await?;
    rows.iter().map(|r| Ok(serde_json::from_str::<Value>(&r.try_get::<String>("j")?)?)).collect()
}

fn staff_only(user: &User) -> laravel::Result<()> {
    if user.staff { Ok(()) } else { Err(laravel::abort(404)) }
}

/// `GET /api/ui/staff/waitlist`: the newest 1,000 entries, each with its pending beta invitation, and the counts.
pub async fn staff_list(Authenticated(user): Authenticated<User>) -> laravel::Result<Json<Value>> {
    staff_only(&user)?;
    let counts = db::query!(
        "SELECT count(*) AS total, count(confirmed_at) AS confirmed, \
           count(*) FILTER (WHERE created_at > now() - interval '7 days') AS week, \
           (SELECT count(*) FROM beta_invites WHERE accepted_at IS NULL AND expires_at > now()) AS invited, \
           (SELECT count(*) FROM beta_invites WHERE accepted_at IS NOT NULL) AS joined FROM waitlist"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::Error::msg("no counts"))?;
    Ok(Json(json!({
        "total": counts.try_get::<i64>("total")?,
        "confirmed": counts.try_get::<i64>("confirmed")?,
        "last_7_days": counts.try_get::<i64>("week")?,
        // Beta invitations: pending (and still usable), and those that made an account
        "invited": counts.try_get::<i64>("invited")?,
        "joined": counts.try_get::<i64>("joined")?,
        "entries": entries(1000).await?,
    })))
}

/// One CSV field: quoted when it needs to be, and with a leading `=`, `+`, `-` or `@` made inert for spreadsheets.
#[must_use]
pub fn csv_field(value: &str) -> String {
    let value =
        if value.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{value}") } else { value.to_string() };
    if value.contains([',', '"', '\n', '\r']) { format!("\"{}\"", value.replace('"', "\"\"")) } else { value }
}

/// `GET /staff/waitlist.csv`: every entry, oldest first.
pub async fn staff_csv(Authenticated(user): Authenticated<User>) -> laravel::Result<laravel::http::Response> {
    staff_only(&user)?;
    let rows = db::query!(
        "SELECT email, COALESCE(use_case, '') AS use_case, COALESCE(note, '') AS note, COALESCE(handle, '') AS handle, \
           source, COALESCE(github_login, '') AS github_login, \
           to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at, \
           COALESCE(to_char(confirmed_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), '') AS confirmed_at \
         FROM waitlist ORDER BY id"
    )
    .select()
    .await?;
    let columns = ["email", "use_case", "note", "handle", "source", "github_login", "created_at", "confirmed_at"];
    let mut out = columns.join(",");
    out.push_str("\r\n");
    for row in rows {
        let fields: Vec<String> =
            columns.iter().map(|c| row.try_get::<String>(*c).map(|v| csv_field(&v))).collect::<laravel::Result<_>>()?;
        let _ = write!(out, "{}\r\n", fields.join(","));
    }
    let day = laravel::now().timestamp().strftime("%Y-%m-%d").to_string();
    Ok(laravel::http::Response::new(out)
        .with_header("content-type", "text/csv; charset=utf-8")
        .with_header("content-disposition", format!("attachment; filename=\"waitlist-{day}.csv\""))
        .with_header("cache-control", "no-store"))
}

pub(crate) fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

fn csrf(session: &Session) -> String {
    format!("<input type=\"hidden\" name=\"_token\" value=\"{}\">", escape(&session.token()))
}

/// The form, with what was typed and the message to show above it.
fn form_page(
    session: &Session,
    prefill: &PrefillQuery,
    hosts: &HostUrls,
    error: Option<(&str, Option<&str>)>,
) -> laravel::http::Response {
    let value = |v: &Option<String>, max: usize| escape(&clean(v.as_deref(), max).unwrap_or_default());
    let checked = |want: &str| if prefill.use_case.as_deref() == Some(want) { " checked" } else { "" };
    let (message, note) = match error {
        Some((m, note)) => (format!("<p class=\"error\" role=\"alert\">{}</p>", escape(m)), note),
        None => (String::new(), None),
    };
    let note = escape(&clean(note, 1000).unwrap_or_default());
    let site = match hosts.site() {
        "" => "https://fleetlayer.ai".to_string(),
        s => s.to_string(),
    };
    let body = format!(
        "<p class=\"eyebrow\">Hosted Fleetlayer</p>\
         <h1>Join the waitlist</h1>\
         <p class=\"lead\">We're building a hosted Fleetlayer: the control plane run for you, and managed machines for your \
         agents, so there's nothing to set up. Fleetlayer stays open source, and you can move to running it yourself at \
         any time.</p>\
         {message}\
         <form method=\"post\" action=\"/waitlist\" class=\"form\">{csrf}\
           <label for=\"email\">Email</label>\
           <input id=\"email\" name=\"email\" type=\"email\" autocomplete=\"email\" required maxlength=\"254\" \
             value=\"{email}\" autofocus>\
           <fieldset><legend>Who's it for? <span class=\"optional\">Optional</span></legend>\
             <label class=\"choice\"><input type=\"radio\" name=\"for\" value=\"own\"{own}> My own agents</label>\
             <label class=\"choice\"><input type=\"radio\" name=\"for\" value=\"team\"{team}> My team's agents</label>\
           </fieldset>\
           <label for=\"note\">How do you run your agents today? <span class=\"optional\">Optional</span></label>\
           <textarea id=\"note\" name=\"note\" rows=\"3\" maxlength=\"1000\" \
             placeholder=\"6 Claude Code sessions in tmux on a home server, Codex on my laptop\">{note}</textarea>\
           <label for=\"handle\">GitHub or X handle <span class=\"optional\">Optional</span></label>\
           <input id=\"handle\" name=\"handle\" type=\"text\" maxlength=\"100\" autocomplete=\"off\" \
             placeholder=\"@yourname\" value=\"{handle}\">\
           <div class=\"hp\" aria-hidden=\"true\"><label for=\"{HONEYPOT}\">Leave this empty</label>\
             <input id=\"{HONEYPOT}\" name=\"{HONEYPOT}\" type=\"text\" tabindex=\"-1\" autocomplete=\"off\"></div>\
           <button type=\"submit\" class=\"btn\">Join the waitlist</button>\
         </form>\
         <p class=\"privacy\">We keep your email address and what you tell us here, and use them only to tell you about \
         hosted Fleetlayer. We'll ask you to confirm your address first, and every email has a link to leave the \
         waitlist and delete it all.</p>\
         <p class=\"muted\"><a href=\"{site}/\">About Fleetlayer</a> · <a href=\"/login\">Sign in</a></p>",
        csrf = csrf(session),
        email = value(&prefill.email, 254),
        own = checked("own"),
        team = checked("team"),
        handle = value(&prefill.handle, 100),
        site = escape(&site),
    );
    html_page("Join the waitlist", &body)
}

/// A page in fleetlayer.ai's colours: the wordmark, then `body`.
pub fn html_page(title: &str, body: &str) -> laravel::http::Response {
    let page = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <meta name=\"color-scheme\" content=\"light dark\"><title>{title} · Fleetlayer</title>\
         <link rel=\"icon\" href=\"data:image/svg+xml,{MARK_URL}\"><style>{STYLE}</style></head><body><main>\
         <a class=\"wordmark\" href=\"/\">{MARK}<span>Fleetlayer</span></a>{body}</main></body></html>",
        title = escape(title),
    );
    laravel::http::Response::new(laravel::view::Html::raw(page)).with_header("cache-control", "no-store")
}

const MARK: &str = "<svg viewBox=\"0 0 1024 1024\" aria-hidden=\"true\"><rect width=\"1024\" height=\"1024\" rx=\"224\" \
    fill=\"#f6f7fa\"/><g fill=\"#2f5fe0\"><rect x=\"200\" y=\"200\" width=\"176\" height=\"176\" rx=\"40\"/><rect \
    x=\"424\" y=\"200\" width=\"176\" height=\"176\" rx=\"40\"/><rect x=\"648\" y=\"200\" width=\"176\" height=\"176\" \
    rx=\"40\"/><rect x=\"200\" y=\"424\" width=\"176\" height=\"176\" rx=\"40\"/><rect x=\"424\" y=\"424\" \
    width=\"176\" height=\"176\" rx=\"40\"/><rect x=\"200\" y=\"648\" width=\"176\" height=\"176\" rx=\"40\"/></g><g \
    fill=\"#cfdcfa\"><rect x=\"648\" y=\"424\" width=\"176\" height=\"176\" rx=\"40\"/><rect x=\"424\" y=\"648\" \
    width=\"176\" height=\"176\" rx=\"40\"/><rect x=\"648\" y=\"648\" width=\"176\" height=\"176\" rx=\"40\"/></g></svg>";

/// The mark as a data URL's text, for the tab icon.
const MARK_URL: &str = "%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 1024 1024'%3E%3Crect width='1024' \
    height='1024' rx='224' fill='%232f5fe0'/%3E%3C/svg%3E";

/// fleetlayer.ai's tokens (site/src/styles/tokens.css in the fleetlayer repo), with system fonts.
const STYLE: &str = ":root{--paper:oklch(98.5% 0.004 250);--paper-2:oklch(96.2% 0.006 252);--ink:oklch(24% 0.02 258);\
--ink-2:oklch(34% 0.018 257);--muted:oklch(50% 0.016 257);--rule:oklch(90% 0.008 255);--rule-2:oklch(84% 0.01 255);\
--accent:oklch(55% 0.2 256);--accent-strong:oklch(48% 0.2 258);--accent-ink:oklch(98.5% 0.004 250);\
--accent-wash:oklch(94% 0.03 256);--fail:oklch(56% 0.19 25);color-scheme:light dark}\
@media (prefers-color-scheme:dark){:root{--paper:oklch(17.5% 0.012 260);--paper-2:oklch(21% 0.014 260);\
--ink:oklch(95% 0.006 255);--ink-2:oklch(85% 0.01 256);--muted:oklch(68% 0.014 257);--rule:oklch(29% 0.016 260);\
--rule-2:oklch(36% 0.018 260);--accent:oklch(72% 0.15 256);--accent-strong:oklch(80% 0.12 256);\
--accent-ink:oklch(17.5% 0.012 260);--accent-wash:oklch(27% 0.05 258);--fail:oklch(70% 0.16 25)}}\
*,*::before,*::after{box-sizing:border-box}\
body{margin:0;min-height:100vh;background:var(--paper);color:var(--ink-2);\
font:16px/1.6 \"Inter Variable\",Inter,ui-sans-serif,system-ui,-apple-system,\"Segoe UI\",sans-serif}\
main{max-width:34rem;margin:0 auto;padding:3rem 1.25rem 4rem}\
h1{font-family:\"Space Grotesk Variable\",\"Space Grotesk\",ui-sans-serif,system-ui,sans-serif;color:var(--ink);\
font-size:clamp(1.875rem,1.4rem + 2vw,2.5rem);letter-spacing:-0.025em;line-height:1.1;margin:0 0 1rem;\
text-wrap:balance}\
p{margin:0 0 1rem;text-wrap:pretty}a{color:var(--accent);text-underline-offset:.2em}\
.wordmark{display:inline-flex;align-items:center;gap:.5rem;color:var(--ink);text-decoration:none;font-weight:600;\
font-family:\"Space Grotesk Variable\",\"Space Grotesk\",ui-sans-serif,system-ui,sans-serif;font-size:1.125rem;\
letter-spacing:-0.02em;margin-bottom:2.5rem}.wordmark svg{width:1.5rem;height:1.5rem}\
.eyebrow{font:500 .75rem/1.4 \"JetBrains Mono Variable\",ui-monospace,\"SF Mono\",Menlo,monospace;\
text-transform:uppercase;letter-spacing:.08em;color:var(--accent);margin-bottom:.5rem}\
.lead{font-size:1.0625rem;color:var(--ink-2);margin-bottom:1.75rem}\
.form{display:grid;gap:.5rem;margin:0 0 1.25rem}\
label,legend{font-weight:600;color:var(--ink);font-size:.9375rem}\
.optional{font-weight:400;color:var(--muted);font-size:.8125rem;margin-left:.25rem}\
input[type=email],input[type=text],textarea{width:100%;font:inherit;color:var(--ink);background:var(--paper);\
border:1px solid var(--rule-2);border-radius:6px;padding:.625rem .75rem;margin-bottom:.75rem}\
input:focus,textarea:focus,button:focus-visible,a:focus-visible{outline:2px solid var(--accent);outline-offset:2px}\
textarea{resize:vertical;min-height:5rem}\
fieldset{border:0;padding:0;margin:0 0 .75rem;display:grid;gap:.25rem}legend{padding:0;margin-bottom:.25rem}\
.choice{font-weight:400;color:var(--ink-2);display:flex;align-items:center;gap:.5rem}\
.choice input{accent-color:var(--accent);width:1rem;height:1rem;margin:0}\
.btn{justify-self:start;font:600 .9375rem/1 inherit;font-family:inherit;color:var(--accent-ink);\
background:var(--accent);border:0;border-radius:6px;padding:.8rem 1.25rem;cursor:pointer}\
.btn:hover{background:var(--accent-strong)}\
.providers{display:grid;gap:.625rem;margin:0 0 1.5rem}.btn-wide{display:block;text-align:center;text-decoration:none;\
justify-self:stretch}.btn-quiet{color:var(--ink);background:var(--paper-2);border:1px solid var(--rule-2)}\
.btn-quiet:hover{background:var(--accent-wash)}\
.hp{position:absolute;left:-10000px;width:1px;height:1px;overflow:hidden}\
.error{color:var(--fail);font-weight:600}\
.privacy{font-size:.875rem;color:var(--muted);border-top:1px solid var(--rule);padding-top:1rem}\
.muted{color:var(--muted);font-size:.875rem}";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_join_is_checked_and_trimmed() {
        let join =
            Join::parse(Some("  Ada@Example.COM "), Some("team"), Some("  my agents \u{7}"), Some(" @ada ")).unwrap();
        assert_eq!(join.email, "ada@example.com");
        assert_eq!(join.use_case, Some("team"));
        assert_eq!(join.note.as_deref(), Some("my agents"));
        assert_eq!(join.handle.as_deref(), Some("@ada"));
        let bare = Join::parse(Some("a@b.co"), Some("other"), Some("  "), None).unwrap();
        assert_eq!((bare.use_case, bare.note, bare.handle), (None, None, None));
        assert!(Join::parse(None, None, None, None).is_err());
        for bad in ["ada", "ada@", "@example.com", "ada@example", "a b@example.com", "a@@example.com", "<a>@x.com"] {
            assert!(Join::parse(Some(bad), None, None, None).is_err(), "{bad}");
        }
        let long = "n".repeat(2000);
        assert_eq!(Join::parse(Some("a@b.co"), None, Some(&long), None).unwrap().note.unwrap().chars().count(), 1000);
    }

    #[test]
    fn csv_fields_are_quoted_and_inert() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
        assert_eq!(csv_field("@ada"), "'@ada");
    }

    #[test]
    fn pages_escape_what_they_show() {
        assert_eq!(escape("<a href=\"x\">'"), "&lt;a href=&quot;x&quot;&gt;&#39;");
    }
}
