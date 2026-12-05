//! Signing in with Google or GitHub: `GET /auth/{google,github}?return_to=…` starts it, `GET /auth/…/callback`
//! finishes it, `POST /auth/logout` ends the session. A link by email is the third way ([`super::email_login`]).
//! Starting from VisualCI's (Apache-2.0, changed: GitHub and Google only, no repository sync, and closed sign-ups send
//! people who aren't invited to the email waitlist).
//!
//! The callback finds the person by their provider identity, else an account with one of their verified email
//! addresses, else makes an account. With sign-ups closed (`FLEETLAYER_WAITLIST=true`), a new account needs an
//! invitation ([`super::beta`]); without one, their verified address joins the waitlist ([`crate::waitlist`]) and they
//! see its page instead. A new account fires [`SignedUp`] (which gives it its own organization).

use laravel::auth::Auth;
use laravel::auth::social::{self, Provider};
use laravel::config::app::Environment;
use laravel::config::social::Social;
use laravel::db;
use laravel::model::create;
use laravel::prelude::*;
use laravel::session::Session;

use crate::config::{DevLogin, SignUps};
use crate::forge::{self, ForgeKind, Identity};
use crate::models::User;

/// Someone signed up: a new account. A listener gives it its own organization.
#[derive(laravel::event::Event, Clone, Debug)]
pub struct SignedUp {
    pub user_id: i64,
    /// `web`, or `mcp: <client id>` when the sign-in came from an MCP client's authorization.
    pub via: String,
}

const RETURN_TO: &str = "auth.return_to";

#[laravel::query]
pub struct StartQuery {
    return_to: Option<String>,
}

fn provider(forge: &str) -> laravel::Result<Provider> {
    match ForgeKind::parse(forge) {
        Some(ForgeKind::Github) => Ok(Provider::GITHUB),
        Some(ForgeKind::Google) => Ok(Provider::GOOGLE),
        None => Err(laravel::abort(404)),
    }
}

/// A path on this site to return to, never another site's URL.
pub(crate) fn safe_return(to: &str) -> Option<String> {
    // Control characters are refused: browsers strip a tab or newline from a Location, so `/\t/evil.com` would
    // become `//evil.com`, another site.
    (to.starts_with('/')
        && !to.starts_with("//")
        && !to.contains('\\')
        && to.len() <= 4000
        && !to.chars().any(char::is_control)
        && is_page(to))
    .then(|| to.to_string())
}

/// Whether a path is a page a person lands on, not an endpoint that answers JSON or does something: the API, the
/// sign-in routes themselves, the OAuth server's token endpoints and the MCP server. The consent page
/// (`/oauth/authorize`) is a page. (3 Dec 2026: the app's signed-out `GET /api/ui/me` was remembered as the page to
/// return to, and signing in landed on its JSON.)
fn is_page(to: &str) -> bool {
    // Judged as the router reads it: `/%61pi/ui/me` and `//api` are the API too
    let path = crate::http::hosts::normalized(to.split(['?', '#']).next().unwrap_or_default());
    let under = |prefix: &str| path == prefix || path.starts_with(&format!("{prefix}/"));
    !(under("/api")
        || under("/auth")
        || under("/mcp")
        || under("/webhooks")
        || under("/internal")
        || (under("/oauth") && !under("/oauth/authorize"))
        || path.starts_with("/.well-known"))
}

/// The page Laravel's `Authenticate` remembered (`url.intended`, the full URL of the page that sent a guest to sign
/// in) as a path on this app, if it's one a person should land on.
fn intended_page(url: &str, hosts: &crate::config::HostUrls) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    // Configured hosts: only the app's own pages. Without them one origin serves everything, and the URL is the
    // request's own.
    if let Some(app) = hosts.app.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
        let app = url::Url::parse(app).ok()?;
        if parsed.host_str() != app.host_str() {
            return None;
        }
    }
    let mut path = parsed.path().to_string();
    if let Some(query) = parsed.query() {
        path = format!("{path}?{query}");
    }
    safe_return(&path)
}

#[laravel::query]
pub struct LoginQuery {
    return_to: Option<String>,
}

/// `GET /login`: where a page that needs a signed-in person sends someone who isn't (sign-in returns to the page they
/// were sent from).
#[laravel::auth::page(login)]
pub async fn login_page(
    session: Session,
    social: laravel::config::Section<Social>,
    Query(q): Query<LoginQuery>,
) -> laravel::http::Response {
    if let Some(to) = q.return_to.as_deref().and_then(safe_return) {
        session.put(RETURN_TO, to);
    }
    sign_in_page(&session, &social, "Sign in", "Sign in to Fleetlayer, or have a link emailed to you.", None)
}

/// The sign-in page: a button for each provider that's set up, and the form that emails a link. `intro` is HTML;
/// `email` fills in the form.
pub(crate) fn sign_in_page(
    session: &Session,
    social: &Social,
    title: &str,
    intro: &str,
    email: Option<&str>,
) -> laravel::http::Response {
    use crate::waitlist::escape;
    let buttons: String = forges(social)
        .into_iter()
        .filter_map(ForgeKind::parse)
        .map(|f| format!("<a class=\"btn btn-wide\" href=\"/auth/{}\">Continue with {}</a>", f.as_str(), f.label()))
        .collect();
    let return_to: Option<String> = session.get(RETURN_TO);
    let body = format!(
        "<h1>{title}</h1><p class=\"lead\">{intro}</p>\
         <div class=\"providers\">{buttons}</div>\
         <form method=\"post\" action=\"/auth/email\" class=\"form\">\
           <input type=\"hidden\" name=\"_token\" value=\"{csrf}\">\
           <input type=\"hidden\" name=\"return_to\" value=\"{return_to}\">\
           <label for=\"email\">Email</label>\
           <input id=\"email\" name=\"email\" type=\"email\" autocomplete=\"email\" required maxlength=\"254\" \
             value=\"{email}\">\
           <button type=\"submit\" class=\"btn btn-quiet\">Email me a sign-in link</button>\
         </form>\
         <p class=\"muted\">Hosted Fleetlayer is invite-only for now. No invitation? <a href=\"/\">Join the waitlist</a>.</p>",
        title = escape(title),
        csrf = escape(&session.token()),
        return_to = escape(return_to.as_deref().unwrap_or_default()),
        email = escape(email.unwrap_or_default()),
    );
    crate::waitlist::html_page(title, &body)
}

/// `GET /auth/{forge}`: off to the forge.
pub async fn start(
    Params(forge): Params<String>,
    Query(q): Query<StartQuery>,
    session: Session,
) -> laravel::Result<Redirect> {
    let provider = provider(&forge)?;
    match q.return_to.as_deref().and_then(safe_return) {
        Some(to) => session.put(RETURN_TO, to),
        None => {
            let _: Option<String> = session.pull(RETURN_TO);
        }
    }
    social::redirect(provider)
}

/// `GET /auth/{forge}/callback`: back from the forge.
pub async fn callback(
    Params(forge): Params<String>,
    auth: Auth<User>,
    sign_ups: laravel::config::Section<SignUps>,
    hosts: laravel::config::Section<crate::config::HostUrls>,
    session: Session,
) -> laravel::Result<laravel::http::Response> {
    let provider = provider(&forge)?;
    let return_to: Option<String> = session.pull(RETURN_TO);
    let profile = match social::user(provider).await {
        Ok(profile) => profile,
        Err(social::Error::Denied) => {
            return Ok(laravel::http::Response::new(Redirect::to(return_to.as_deref().unwrap_or("/"))));
        }
        Err(e) => return Err(e.into()),
    };
    let sign_in = match ForgeKind::parse(&forge) {
        Some(ForgeKind::Google) => forge::google::sign_in(&profile),
        _ => forge::github::sign_in(&profile).await?,
    };

    let mut admission = None;
    if sign_ups.closed() && is_new_person(&sign_in.identity).await? {
        // Claimed before the account is made, so one invitation makes one account
        admission = super::beta::claim(super::beta::admits(&sign_in.identity, &session).await?).await?;
        if admission.is_none() {
            return crate::waitlist::from_sign_in(&sign_in.identity, &session).await;
        }
    }
    let (user, created) = match user_for_sign_in(&sign_in.identity).await {
        Ok(found) => found,
        Err(e) => {
            super::beta::release(admission).await?;
            return Err(e);
        }
    };
    if created {
        if let Some(admission) = admission {
            super::beta::admitted(user.id, admission, Some(&session)).await?;
        }
        SignedUp { user_id: user.id, via: "web".to_string() }.dispatch().await?;
    }
    auth.login(&user).await?;
    // Back where they started: the return address they came with, else the page that sent them to sign in, else the
    // app
    let back = match return_to {
        Some(to) => Redirect::to(to),
        // Laravel's `Authenticate` keeps the page it sent them from under this key (`Redirect::intended`, which
        // needs a route for its fallback)
        None => Redirect::to(
            session
                .pull::<String>("url.intended")
                .and_then(|url| intended_page(&url, &hosts))
                .unwrap_or_else(|| "/".to_string()),
        ),
    };
    Ok(laravel::http::Response::new(back).with_cookie(signed_in_hint(&hosts, true)))
}

/// `GET /auth/session`: whether this browser is signed in, for fleetlayer.ai's static pages ("Open app" instead of
/// "Sign in"): the name and avatar for the button, and the organization when there's just one, so the button goes
/// straight to it. The site reads it with credentials, so it answers CORS for the site's own origin alone
/// (`FLEETLAYER_SITE_URL`, exactly), never a reflected one, and is never cached.
pub async fn session(
    auth: Auth<User>,
    hosts: laravel::config::Section<crate::config::HostUrls>,
    headers: axum::http::HeaderMap,
) -> laravel::Result<laravel::http::Response> {
    let user = auth.user().await?;
    // The site's hint follows the answer: renewed while signed in, cleared once the session has gone.
    let hinted = headers
        .get_all(axum::http::header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .any(|c| c.trim() == format!("{SIGNED_IN_HINT}=1"));
    let hint = match (&user, hinted) {
        (Some(_), _) => Some(signed_in_hint(&hosts, true)),
        (None, true) => Some(signed_in_hint(&hosts, false)),
        (None, false) => None,
    };
    let body = match user {
        Some(user) => {
            let user_id = user.id;
            let orgs = db::query!(
                "SELECT o.slug FROM organizations o JOIN memberships m ON m.organization_id = o.id \
                 WHERE m.user_id = {user_id} ORDER BY o.slug LIMIT 2"
            )
            .select_as::<String>()
            .await
            .unwrap_or_default();
            let org = (orgs.len() == 1).then(|| orgs[0].clone());
            serde_json::json!({ "signed_in": true, "name": user.name, "avatar_url": user.avatar_url, "org": org })
        }
        None => serde_json::json!({ "signed_in": false }),
    };
    let mut response = laravel::http::Response::new(Json(body))
        .with_header("cache-control", "no-store")
        .with_header("vary", "Origin, Cookie");
    if let Some(hint) = hint {
        response = response.with_cookie(hint);
    }
    let site = hosts.site.as_deref().map(|s| s.trim_end_matches('/').to_string());
    if let (Some(origin), Some(site)) = (headers.get(axum::http::header::ORIGIN).and_then(|o| o.to_str().ok()), site)
        && origin == site
    {
        response = response
            .with_header("access-control-allow-origin", origin.to_string())
            .with_header("access-control-allow-credentials", "true");
    }
    Ok(response)
}

/// The providers a person can sign in with here: those whose OAuth application has both its ID and its secret
/// (`GOOGLE_CLIENT_ID` and `_SECRET`, `GITHUB_CLIENT_ID` and `_SECRET`, which the framework's social login reads).
#[must_use]
pub fn forges(social: &Social) -> Vec<&'static str> {
    ["google", "github"].into_iter().filter(|forge| social.client(forge).is_some()).collect()
}

/// `GET /auth/providers`: the sign-in buttons the web app shows.
pub async fn providers(
    social: laravel::config::Section<Social>,
    dev: laravel::config::Section<DevLogin>,
) -> Json<serde_json::Value> {
    // `email`: the sign-in link by email, always offered
    Json(serde_json::json!({ "forges": forges(&social), "email": true, "dev_login": dev.allowed() }))
}

/// Whether `env` is a development one (`local` or `testing`), where the development sign-in may run.
fn development(env: &Environment) -> bool {
    matches!(env, Environment::Local | Environment::Testing)
}

impl DevLogin {
    /// Whether the development sign-in is on here: the flag, in development.
    #[must_use]
    pub fn allowed(&self) -> bool {
        self.enabled && development(&laravel::config().app.env)
    }

    /// Whether to register `POST /auth/dev-login` at all: only in development, with the flag on. Anywhere else the
    /// route doesn't exist.
    #[must_use]
    pub fn routable(config: &laravel::config::Config) -> bool {
        config.section::<Self>().enabled && development(&config.app.env)
    }

    /// Anything but development refuses to boot with `FLEETLAYER_DEV_LOGIN` on: it would let anyone sign in as anyone.
    ///
    /// # Errors
    /// That.
    pub fn check(&self, env: &Environment) -> laravel::Result<()> {
        if self.enabled && !development(env) {
            return Err(laravel::Error::msg(format!(
                "FLEETLAYER_DEV_LOGIN is on with APP_ENV={}: it lets anyone sign in as anyone, so it runs only in local or \
                 testing. Remove it from the environment.",
                env.as_str()
            )));
        }
        Ok(())
    }
}

#[laravel::input]
#[validate(anyone)]
pub struct DevLoginInput {
    #[validate(required, email)]
    email: String,
}

/// `POST /auth/dev-login` (development and tests only, registered only when [`DevLogin::routable`]): signs in as the
/// user with this email, made if there's none (verified, and asked how they heard about Fleetlayer like any new
/// account). It checks [`DevLogin::allowed`] again itself.
pub async fn dev_login(
    dev: laravel::config::Section<DevLogin>,
    auth: Auth<User>,
    hosts: laravel::config::Section<crate::config::HostUrls>,
    Valid(p): Valid<DevLoginInput>,
) -> laravel::Result<laravel::http::Response> {
    if !dev.allowed() {
        return Err(laravel::abort(404));
    }
    let email = p.email.trim().to_lowercase();
    let user = match User::query().filter(User::email.eq(&email)).first().await? {
        Some(user) => user,
        None => {
            let name = email.split('@').next().unwrap_or("dev").to_string();
            create_user(&name, &email, true, None, "dev").await?
        }
    };
    auth.login(&user).await?;
    Ok(laravel::http::Response::new(Json(serde_json::json!({ "ok": true }))).with_cookie(signed_in_hint(&hosts, true)))
}

/// `POST /auth/logout`: the session ends, and so does the site's hint.
pub async fn logout(
    auth: Auth<User>,
    hosts: laravel::config::Section<crate::config::HostUrls>,
) -> laravel::Result<laravel::http::Response> {
    auth.logout().await?;
    Ok(laravel::http::Response::new(Json(serde_json::json!({ "ok": true }))).with_cookie(signed_in_hint(&hosts, false)))
}

/// The cookie fleetlayer.ai's static pages read to show "Open app" instead of "Sign in": `1` while signed in. It says
/// nothing else, so it's readable by the site's script (not `HttpOnly`) and not encrypted (`EncryptCookies` passes it
/// through). On the site's domain when the app is one of its subdomains (`Domain=fleetlayer.ai`), host-only otherwise.
pub const SIGNED_IN_HINT: &str = "fl_signed_in";
/// How long the hint lasts: today's session's 30 days, renewed by every `/auth/session`.
const HINT_DAYS: i64 = 30;

/// The hint, set (`on`) or cleared.
pub fn signed_in_hint(hosts: &crate::config::HostUrls, on: bool) -> laravel::cookie::Cookie {
    use laravel::time::ToSpan;
    let host = |url: &Option<String>| {
        let url = url.as_deref()?.trim();
        let rest = url.split_once("://").map_or(url, |(_, r)| r);
        let host = rest.split(['/', ':']).next()?.to_ascii_lowercase();
        (!host.is_empty()).then_some(host)
    };
    let domain = match (host(&hosts.site), host(&hosts.app)) {
        (Some(site), Some(app)) if app.ends_with(&format!(".{site}")) => Some(site),
        _ => None,
    };
    let production = laravel::config().app.env.is_production();
    let mut cookie = laravel::cookie::Cookie::new(SIGNED_IN_HINT, if on { "1" } else { "" })
        .path("/")
        .http_only(false)
        .secure(production)
        .same_site(laravel::cookie::SameSite::Lax)
        .max_age(if on { HINT_DAYS.days() } else { 0.seconds() });
    if let Some(domain) = domain {
        cookie = cookie.domain(domain);
    }
    cookie
}

impl SignUps {
    /// Whether someone new goes on the waitlist instead of getting an account (`FLEETLAYER_WAITLIST`, which production
    /// must set either way).
    #[must_use]
    pub fn closed(&self) -> bool {
        self.waitlist.unwrap_or(false)
    }
}

/// The user who owns this forge identity, if anyone.
async fn identity_owner(id: &Identity) -> laravel::Result<Option<i64>> {
    let (forge, site, forge_id) = (id.forge.as_str(), id.site.as_str(), id.id.as_str());
    db::query!("SELECT user_id FROM identities WHERE forge = {forge} AND site = {site} AND forge_user_id = {forge_id}")
        .scalar::<i64>()
        .await
}

async fn user_by_email(id: &Identity) -> laravel::Result<Option<User>> {
    for address in id.trusted_emails() {
        if let Some(user) = User::query().filter(db::raw!("lower(email) = {address}")).first().await? {
            return Ok(Some(user));
        }
    }
    Ok(None)
}

/// Whether this sign-in would make a new account.
async fn is_new_person(id: &Identity) -> laravel::Result<bool> {
    Ok(identity_owner(id).await?.is_none() && user_by_email(id).await?.is_none())
}

/// The user a sign-in belongs to, and whether it was made just now.
async fn user_for_sign_in(id: &Identity) -> laravel::Result<(User, bool)> {
    if let Some(owner) = identity_owner(id).await? {
        let user = User::find(owner).await?.ok_or_else(|| laravel::abort(404))?;
        let (login, forge, site, forge_id) = (id.login.as_str(), id.forge.as_str(), id.site.as_str(), id.id.as_str());
        db::query!(
            "UPDATE identities SET login = {login}, updated_at = now() \
             WHERE forge = {forge} AND site = {site} AND forge_user_id = {forge_id}"
        )
        .update()
        .await?;
        return Ok((user, false));
    }
    let (user, created) = match user_by_email(id).await? {
        Some(u) => (u, false),
        None => (new_user(id).await?, true),
    };
    let (user_id, forge, site, forge_id, login) =
        (user.id, id.forge.as_str(), id.site.as_str(), id.id.as_str(), id.login.as_str());
    db::query!(
        "INSERT INTO identities (user_id, forge, site, forge_user_id, login, created_at, updated_at) \
         VALUES ({user_id}, {forge}, {site}, {forge_id}, {login}, now(), now())"
    )
    .insert()
    .await?;
    Ok((user, created))
}

async fn new_user(id: &Identity) -> laravel::Result<User> {
    // An account with no trusted address gets a placeholder unique to the forge account
    let email = id
        .trusted_emails()
        .first()
        .cloned()
        .unwrap_or_else(|| format!("{}+{}@users.noreply.{}.fleetlayer.ai", id.id, id.login, id.forge.as_str()));
    let name = id.name.clone().unwrap_or_else(|| id.login.clone());
    let user =
        new_account(&name, &email, !id.trusted_emails().is_empty(), id.avatar_url.clone(), id.forge.as_str()).await?;
    Ok(user)
}

/// A new account, and for anything but a provider's sign-in (whose callback fires it after recording the identity)
/// its [`SignedUp`]: the email link's (`via` `email`) and the development sign-in's (`dev`).
///
/// # Errors
/// On a database error.
pub(crate) async fn create_user(
    name: &str,
    email: &str,
    verified: bool,
    avatar_url: Option<String>,
    via: &str,
) -> laravel::Result<User> {
    let user = new_account(name, email, verified, avatar_url, via).await?;
    SignedUp { user_id: user.id, via: if via == "dev" { "dev" } else { "web" }.to_string() }.dispatch().await?;
    Ok(user)
}

/// The row of a new account, asked once how they heard about Fleetlayer. `signup_via` records how they signed up
/// (`github`, `google`, `email`, `dev`) for the team's sign-up notice.
async fn new_account(
    name: &str,
    email: &str,
    verified: bool,
    avatar_url: Option<String>,
    signup_via: &str,
) -> laravel::Result<User> {
    let user = create!(User {
        pid: laravel::str::uuid7(),
        name: name.to_string(),
        email: email.to_string(),
        email_verified_at: verified.then(laravel::now),
        avatar_url: avatar_url,
        staff: false,
    })
    .await?;
    // "How did you hear about Fleetlayer?" is asked once, after sign-up; the team's email waits for it
    let user_id = user.id;
    db::query!("UPDATE users SET heard_about_pending = true, signup_via = {signup_via} WHERE id = {user_id}")
        .update()
        .await?;
    Ok(user)
}
