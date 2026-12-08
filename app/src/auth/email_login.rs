//! Signing in with a link by email (sc-9501): for people without a Google or GitHub account they'd rather use.
//!
//! 1. `POST /auth/email` takes an address. A link goes to it when it has an account, when sign-ups are open, or when
//!    it's admitted to the beta ([`super::beta::admission`]: its own invitation, the one this browser opened at
//!    `/join/<token>`, or an organization's invitation). The answer is the same "check your inbox" page whatever
//!    happened, so it never says whether an address has an account.
//! 2. The link (`GET /auth/email/sign-in?t=<token>`) opens a page with one button that posts it back, because mail
//!    scanners follow links. It works once, for [`LINK_MINUTES`] minutes, and in any browser. The token is in the query,
//!    never the path, because request logs and traces record paths.
//! 3. `POST /auth/email/sign-in` spends it and signs in: the account with that address (now verified), or a new one.
//!
//! Only the token's SHA-256 is kept. Limits: [`LINKS_PER_ADDRESS_10_MIN`] tries for one email address in ten minutes
//! and [`LINKS_PER_ADDRESS_DAY`] a day, counted alike whether a link went or not (so the limit says nothing about
//! which addresses have accounts), and [`TRIES_PER_NETWORK_HOUR`] tries an hour from one network address (an IPv6
//! address by its /64). Both are counted by HMACs. Rows go after a day, and a sent link's email body an hour after it
//! went ([`prune`]).

use laravel::auth::Auth;
use laravel::db;
use laravel::http::{Next, Request, Response, middleware};
use laravel::prelude::*;
use laravel::session::Session;

use super::beta::{self, Admission};
use crate::config::{HostUrls, SignUps};
use crate::models::{User, token_hash};
use crate::notify::{self, Kind, To};
use crate::waitlist::{escape, html_page};

/// How long a link works.
pub const LINK_MINUTES: i32 = 15;
/// Links one email address gets in ten minutes, and in a day.
pub const LINKS_PER_ADDRESS_10_MIN: i64 = 3;
pub const LINKS_PER_ADDRESS_DAY: i64 = 10;
/// Tries from one network address in an hour.
pub const TRIES_PER_NETWORK_HOUR: i64 = 20;

pub fn routes(route: &mut Router) {
    route.post("/auth/email", request_link).middleware(limit_tries);
    route.get("/auth/email/sign-in", link_page);
    route.post("/auth/email/sign-in", use_link);
}

/// The network address a request came from, as an HMAC.
#[derive(Clone, Debug)]
pub struct NetworkHash(pub String);

/// Route middleware for `POST /auth/email`: past [`TRIES_PER_NETWORK_HOUR`] tries an hour from one network address,
/// a 429 page. Tries are counted by the links sent; each one is recorded, sent or not.
#[middleware]
pub async fn limit_tries(request: Request, next: Next) -> Response {
    let address = crate::waitlist::keyed_hash(&network(request.ip()));
    let tries: laravel::Result<Option<i64>> = db::query!(
        "SELECT count(*) FROM email_logins WHERE address_hash = {address} AND created_at > now() - interval '1 hour'"
    )
    .scalar()
    .await;
    match tries {
        Ok(Some(n)) if n >= TRIES_PER_NETWORK_HOUR => return too_many(),
        Err(e) => tracing::warn!(error = %e, "email sign-in limit"),
        _ => {}
    }
    let mut http = request.into_http();
    http.extensions_mut().insert(NetworkHash(address));
    next.run(Request::from_http(http)).await
}

/// A network address as the limit counts it: an IPv4 address whole, an IPv6 address by its /64 (one site's).
fn network(ip: std::net::IpAddr) -> String {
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

fn too_many() -> Response {
    html_page(
        "Too many tries",
        "<h1>Too many tries</h1><p>We've sent a lot of sign-in links just now. Try again in a few minutes.</p>",
    )
    .with_status(429)
    .with_header("retry-after", "600")
}

#[laravel::input]
#[validate(anyone)]
pub struct LinkInput {
    email: Option<String>,
    return_to: Option<String>,
}

/// Whether a link may go to `email`, and the beta invitation it carries for a new account.
async fn may_have_link(email: &str, session: &Session) -> laravel::Result<Option<Option<i64>>> {
    let account: Option<i64> = db::query!("SELECT id FROM users WHERE lower(email) = {email}").scalar().await?;
    if account.is_some() || !laravel::config().section::<SignUps>().closed() {
        return Ok(Some(None));
    }
    Ok(match beta::admission(&[email.to_string()], None, Some(session), None).await? {
        Some(Admission::Invite(id)) => Some(Some(id)),
        Some(Admission::OrgInvitation(_)) => Some(None),
        None => None,
    })
}

/// `POST /auth/email`: send a sign-in link, when one may go ([`may_have_link`]); the same page either way.
pub async fn request_link(
    session: Session,
    network: Option<axum::Extension<NetworkHash>>,
    Valid(p): Valid<LinkInput>,
) -> laravel::Result<laravel::http::Response> {
    let email = p.email.as_deref().unwrap_or_default().trim().to_lowercase();
    if !crate::waitlist::valid_email(&email) {
        // The form again with what they typed, and the page they were on kept for the next try
        if let Some(to) = p.return_to.as_deref().and_then(super::sign_in::safe_return) {
            session.put(super::sign_in::RETURN_TO, to);
        }
        let social = laravel::config().social.clone();
        return Ok(
            sign_in_again(&session, &social, "That doesn't look like an email address.", &email).with_status(422)
        );
    }
    let email_hash = crate::waitlist::keyed_hash(&format!("email:{email}"));
    let counts = db::query!(
        "SELECT count(*) FILTER (WHERE created_at > now() - interval '10 minutes') AS recent, count(*) AS today \
         FROM email_logins WHERE email_hash = {email_hash} AND created_at > now() - interval '1 day'"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::Error::msg("no counts"))?;
    if counts.try_get::<i64>("recent")? >= LINKS_PER_ADDRESS_10_MIN
        || counts.try_get::<i64>("today")? >= LINKS_PER_ADDRESS_DAY
    {
        return Ok(too_many());
    }
    let address = network.map(|n| n.0.0.clone()).unwrap_or_default();
    let return_to = p.return_to.as_deref().and_then(super::sign_in::safe_return);
    let (token, minutes) = (laravel::str::random(40), LINK_MINUTES);
    let hash = token_hash(&token);
    match may_have_link(&email, &session).await? {
        Some(invite) => {
            let id: i64 = db::query!(
                "INSERT INTO email_logins (email, email_hash, token_hash, address_hash, beta_invite_id, return_to, \
                   expires_at) VALUES ({email}, {email_hash}, {hash}, {address}, {invite}, {return_to}, \
                   now() + make_interval(mins => {minutes})) RETURNING id"
            )
            .scalar()
            .await?
            .ok_or_else(|| laravel::Error::msg("no email login id"))?;
            // This browser asked for it: its link page needn't warn (sc-10760)
            let mut asked: Vec<i64> = session.get(ASKED_KEY).unwrap_or_default();
            asked.push(id);
            let keep = asked.len().saturating_sub(10);
            session.put(ASKED_KEY, asked.split_off(keep));
            let base = laravel::config().section::<HostUrls>().app_url().to_string();
            let kind = Kind::SignInLink { url: format!("{base}/auth/email/sign-in?t={token}"), minutes: LINK_MINUTES };
            notify::queue(&kind, To::Address(email.clone()), None, &format!("sign_in_link:{id}")).await?;
        }
        // Nothing goes, but the try counts like a sent one, for the address and the network. The address itself isn't
        // kept: its HMAC stands in. Someone an organization invited joins the waitlist instead.
        None => {
            let base = laravel::config().section::<HostUrls>().app_url().to_string();
            beta::email_to_waitlist(&email, &base).await?;
            db::query!(
                "INSERT INTO email_logins (email_hash, token_hash, address_hash, expires_at, used_at) \
                 VALUES ({email_hash}, {hash}, {address}, now(), now())"
            )
            .insert()
            .await?;
        }
    }
    Ok(html_page(
        "Check your inbox",
        &format!(
            "<h1>Check your inbox</h1><p>If {} has an account or an invitation, we've sent it a link to sign in. It \
             works once, for {LINK_MINUTES} minutes, and it might land in spam.</p><p class=\"muted\">No account yet? \
             Hosted Fleetlayer is invite-only for now: <a href=\"/\">join the waitlist</a>.</p>",
            escape(&email)
        ),
    ))
}

/// The sign-in page again, with a message and the address they typed.
fn sign_in_again(
    session: &Session,
    social: &laravel::config::social::Social,
    message: &str,
    email: &str,
) -> laravel::http::Response {
    super::sign_in::sign_in_page(
        session,
        social,
        "Sign in",
        &format!("<span class=\"error\">{}</span>", escape(message)),
        Some(email),
        false,
    )
}

/// The session key listing the links this browser asked for (the newest ten), by ID.
const ASKED_KEY: &str = "email_login.asked";

/// The link `token` names, when it can still be used: its ID and address.
async fn live_link(token: &str) -> laravel::Result<Option<(i64, String)>> {
    let hash = token_hash(token.trim());
    let row = db::query!(
        "SELECT id, email FROM email_logins WHERE token_hash = {hash} AND used_at IS NULL AND expires_at > now()"
    )
    .select_one()
    .await?;
    row.map(|r| Ok((r.try_get("id")?, r.try_get("email")?))).transpose()
}

fn expired() -> laravel::http::Response {
    html_page(
        "This link doesn't work any more",
        &format!(
            "<h1>This link doesn't work any more</h1><p>Sign-in links work once, for {LINK_MINUTES} minutes. \
             <a href=\"/login\">Ask for a new one</a>.</p>"
        ),
    )
    .with_status(404)
}

#[laravel::query]
pub struct LinkQuery {
    t: Option<String>,
}

#[laravel::input]
#[validate(anyone)]
pub struct UseInput {
    t: Option<String>,
}

/// `GET /auth/email/sign-in?t=…`: the button that signs in. Opened in another browser than the one that asked for the
/// link (a phone's mail app, or someone else's link sent to trick them into their account), it warns first
/// (sc-10760).
pub async fn link_page(Query(q): Query<LinkQuery>, session: Session) -> laravel::Result<laravel::http::Response> {
    let token = q.t.unwrap_or_default();
    if token.is_empty() || token.len() > 100 {
        return Ok(expired());
    }
    let Some((id, email)) = live_link(&token).await? else { return Ok(expired()) };
    let asked_here = session.get::<Vec<i64>>(ASKED_KEY).unwrap_or_default().contains(&id);
    let warning = if asked_here {
        String::new()
    } else {
        format!(
            "<p class=\"error\" role=\"alert\">This link was asked for in another browser. Only sign in if you asked for it, for \
             {}: someone may have sent you a link to their own account.</p>",
            escape(&email)
        )
    };
    Ok(html_page(
        "Sign in to Fleetlayer",
        &format!(
            "<h1>Sign in to Fleetlayer</h1><p>Sign in as {}.</p>{warning}<form method=\"post\" action=\"/auth/email/sign-in\">\
             <input type=\"hidden\" name=\"t\" value=\"{}\"><input type=\"hidden\" name=\"_token\" value=\"{}\">\
             <button type=\"submit\" class=\"btn\">Sign in</button></form>",
            escape(&email),
            escape(token.trim()),
            escape(&session.token()),
        ),
    ))
}

/// `POST /auth/email/sign-in`: spend the link and sign in, to the account with its address or a new one.
pub async fn use_link(
    auth: Auth<User>,
    session: Session,
    sign_ups: laravel::config::Section<SignUps>,
    hosts: laravel::config::Section<HostUrls>,
    Valid(p): Valid<UseInput>,
) -> laravel::Result<laravel::http::Response> {
    let token = p.t.unwrap_or_default();
    if token.is_empty() || token.len() > 100 {
        return Ok(expired());
    }
    let hash = token_hash(token.trim());
    // Spent here, once: a second click, or a second tab, finds nothing
    let row = db::query!(
        "UPDATE email_logins SET used_at = now() \
         WHERE token_hash = {hash} AND used_at IS NULL AND expires_at > now() AND email IS NOT NULL \
         RETURNING lower(email) AS email, beta_invite_id, return_to"
    )
    .select_one()
    .await?;
    let Some(row) = row else { return Ok(expired()) };
    let email: String = row.try_get("email")?;
    let bound: Option<i64> = row.try_get("beta_invite_id")?;
    let return_to: Option<String> = row.try_get("return_to")?;

    let existing = User::query().filter(db::raw!("lower(email) = {email}")).first().await?;
    let user = match existing {
        Some(user) => {
            let id = user.id;
            db::query!(
                "UPDATE users SET email_verified_at = COALESCE(email_verified_at, now()), updated_at = now() \
                 WHERE id = {id}"
            )
            .update()
            .await?;
            user
        }
        None => {
            let admission = if sign_ups.closed() {
                // Claimed before the account is made, so one invitation makes one account
                let admission = beta::admission(std::slice::from_ref(&email), None, Some(&session), bound).await?;
                match beta::claim(admission).await? {
                    Some(a) => Some(a),
                    None => {
                        return Ok(html_page(
                            "Your invitation has gone",
                            "<h1>Your invitation has gone</h1><p>It expired, or it was used, before you signed in. \
                             Hosted Fleetlayer is invite-only for now: ask us for a new invitation at \
                             <a href=\"mailto:support@fleetlayer.ai\">support@fleetlayer.ai</a>, or \
                             <a href=\"/\">join the waitlist</a>.</p>",
                        )
                        .with_status(403));
                    }
                }
            } else {
                None
            };
            let name = email.split('@').next().unwrap_or("you").to_string();
            let user = match super::sign_in::create_user(&name, &email, true, None, "email").await {
                Ok(user) => user,
                Err(e) => {
                    beta::release(admission).await?;
                    return Err(e);
                }
            };
            if let Some(admission) = admission {
                beta::admitted(user.id, admission, Some(&session)).await?;
            }
            user
        }
    };
    auth.login(&user).await?;
    super::recent::signed_in(&session);
    let back = return_to.unwrap_or_else(|| "/".to_string());
    Ok(laravel::http::Response::new(Redirect::to(back)).with_cookie(super::sign_in::signed_in_hint(&hosts, true)))
}

/// What [`prune`] removed.
#[derive(Debug, Default)]
pub struct Pruned {
    pub links: u64,
    pub emails_cleared: u64,
}

/// Hourly, beside the waitlist's prune: links and tries go after a day with their emails, and a sent link's email
/// body an hour after it went.
///
/// # Errors
/// On a database error.
pub async fn prune() -> laravel::Result<Pruned> {
    let links = db::query!("DELETE FROM email_logins WHERE created_at < now() - interval '1 day'").delete().await?;
    db::query!("DELETE FROM emails WHERE kind = 'sign_in_link' AND created_at < now() - interval '1 day'")
        .delete()
        .await?;
    let emails_cleared = db::query!(
        "UPDATE emails SET data = '{{}}'::jsonb, text_body = NULL, html_body = NULL, updated_at = now() \
         WHERE kind = 'sign_in_link' AND state = 'sent' AND sent_at < now() - interval '1 hour' \
           AND (data <> '{{}}'::jsonb OR text_body IS NOT NULL OR html_body IS NOT NULL)"
    )
    .update()
    .await?;
    Ok(Pruned { links, emails_cleared })
}
