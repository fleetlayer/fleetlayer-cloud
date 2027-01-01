//! Signing in with GitHub (Laravel's social login and GitHub's API, both faked): a new person gets an account and
//! its identity, a returning one is found by their GitHub ID, an existing account by a verified email, and with
//! sign-ups closed a new person goes on the waitlist instead.

use app::models::User;
use laravel::auth::social::{self, Provider};
use laravel::db;
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;

/// GitHub's API as a sign-in reads it: one verified address and one repository the person can push to.
fn github() -> client::HttpFake {
    client::fake()
        .with(
            "api.github.com/user/emails*",
            json!([
                { "email": "Ada@Example.com", "primary": true, "verified": true },
                { "email": "old@example.com", "primary": false, "verified": false },
            ]),
        )
        .with(
            "api.github.com/user/installations/*/repositories*",
            json!({ "repositories": [
            { "id": 9, "full_name": "acme/web", "permissions": { "admin": false, "push": true, "pull": true } },
        ] }),
        )
        .with("api.github.com/user/installations*", json!({ "installations": [{ "id": 1 }] }))
}

fn ada() -> social::FakeUser {
    social::User::fake("gh-1").name("Ada Lovelace").raw(json!({ "login": "ada" })).verified_email("ada@example.com")
}

async fn identities_of(user_id: i64) -> laravel::Result<i64> {
    Ok(db::query!("SELECT count(*) FROM identities WHERE user_id = {user_id}").scalar::<i64>().await?.unwrap_or(0))
}

#[laravel::test]
async fn a_new_person_gets_an_account_and_returns_where_they_started(app: Application) -> laravel::Result<()> {
    let _github = github();
    let _social = social::fake().with(Provider::GITHUB, ada());

    let start = app.get("/auth/github?return_to=/acme/web/builds/3").await;
    start.assert_redirect();
    let done = app.get("/auth/github/callback").with_cookies_from(&start).await;
    done.assert_redirect_to("/acme/web/builds/3");
    // The site's hint: plain, so its script can read it
    done.assert_cookie("fl_signed_in", "1");

    let user = User::first_where(User::email.eq("ada@example.com")).await?.expect("an account");
    assert_eq!(user.name, "Ada Lovelace");
    assert!(user.email_verified_at.is_some());
    assert_eq!(identities_of(user.id).await?, 1);
    app.get("/auth/session")
        .with_cookies_from(&done)
        .await
        .assert_ok()
        .assert_json_path("signed_in", true)
        .assert_json_path("name", "Ada Lovelace");
    // The session is a row in Postgres (SESSION_DRIVER=database, as in production), under the user's pid
    let pid = user.pid;
    let sessions: i64 = db::query!("SELECT count(*) FROM sessions WHERE user_id = {pid}").scalar().await?.unwrap_or(0);
    assert_eq!(sessions, 1);

    // Again: the same account, found by the GitHub ID
    let again = app.get("/auth/github/callback").await;
    again.assert_redirect_to("/");
    assert_eq!(User::query().count().await?, 1);
    Ok(())
}

#[laravel::test]
async fn an_existing_account_is_found_by_a_verified_email(app: Application) -> laravel::Result<()> {
    let _github = github();
    let _social = social::fake().with(Provider::GITHUB, ada());
    let existing =
        create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: false }).await?;

    app.get("/auth/github/callback").await.assert_redirect_to("/");
    assert_eq!(User::query().count().await?, 1, "no second account");
    assert_eq!(identities_of(existing.id).await?, 1, "the GitHub account is linked to it");
    // Its owner hears, once (sc-10760)
    let eid = existing.id;
    let emails: Vec<String> = db::query!("SELECT kind FROM emails WHERE user_id = {eid}").select_as().await?;
    assert_eq!(emails, ["identity_linked"]);
    app.get("/auth/github/callback").await.assert_redirect_to("/");
    let emails: Vec<String> = db::query!("SELECT kind FROM emails WHERE user_id = {eid}").select_as().await?;
    assert_eq!(emails.len(), 1, "signing in again links nothing new");
    Ok(())
}

/// sc-10760: a staff account links its first sign-in by address (`user:create` makes it with none), and no other.
#[laravel::test]
async fn a_staff_account_is_linked_by_its_address_only_once(app: Application) -> laravel::Result<()> {
    let _github = github();
    let staff =
        create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: true }).await?;
    {
        let _social = social::fake().with(Provider::GITHUB, ada());
        app.get("/auth/github/callback").await.assert_redirect_to("/");
    }
    assert_eq!(identities_of(staff.id).await?, 1, "its first sign-in is linked");

    // Another GitHub account vouching for the same address isn't
    let _social = social::fake().with(
        Provider::GITHUB,
        social::User::fake("gh-2").name("Mallory").raw(json!({ "login": "mallory" })).verified_email("ada@example.com"),
    );
    app.get("/auth/github/callback").await.assert_status(403);
    assert_eq!(identities_of(staff.id).await?, 1);
    assert_eq!(User::query().count().await?, 1, "no second account either");
    Ok(())
}

#[laravel::test]
async fn an_unsafe_return_address_is_ignored(app: Application) -> laravel::Result<()> {
    let _github = github();
    let _social = social::fake().with(Provider::GITHUB, ada());
    let long = format!("/{}", "a".repeat(4000));
    for to in
        ["//evil.example/x", "/%09/evil.example", "/%0a/evil.example", "/%0d/evil.example", "/%5C/evil.example", &long]
            .into_iter()
            // Not pages: JSON endpoints, the sign-in itself and the webhooks
            .chain(["/api/ui/me", "/%2561pi/ui/me", "/auth/github", "/webhooks/stripe"])
    {
        let start = app.get(format!("/auth/github?return_to={to}")).await;
        app.get("/auth/github/callback").with_cookies_from(&start).await.assert_redirect_to("/");
    }
    Ok(())
}

#[laravel::test]
async fn an_unknown_forge_is_not_found(app: Application) -> laravel::Result<()> {
    app.get("/auth/bitbucket").await.assert_status(404);
    Ok(())
}

fn closed() -> Application {
    app::testing::configure().with_env("FLEETLAYER_WAITLIST", "true").create()
}

#[laravel::test(app = closed)]
async fn with_sign_ups_closed_someone_new_goes_on_the_waitlist(app: Application) -> laravel::Result<()> {
    let _github = github();
    let _social = social::fake().with(Provider::GITHUB, ada());
    let r = app.get("/auth/github/callback").await;
    r.assert_ok().assert_see("You're on the waitlist").assert_see("ada@example.com");
    assert!(User::first_where(User::email.eq("ada@example.com")).await?.is_none(), "no account");
    let rows = db::query!("SELECT github_login, email, source, confirmed_at IS NOT NULL AS confirmed FROM waitlist")
        .select()
        .await?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].try_get::<String>("github_login")?, "ada");
    assert_eq!(rows[0].try_get::<String>("source")?, "github");
    assert!(rows[0].try_get::<bool>("confirmed")?, "GitHub verified the address");
    app.get("/auth/session").with_cookies_from(&r).await.assert_json_path("signed_in", false);

    Ok(())
}

#[laravel::test(app = closed)]
async fn with_sign_ups_closed_someone_with_an_account_still_signs_in(app: Application) -> laravel::Result<()> {
    let _github = github();
    let _social = social::fake().with(Provider::GITHUB, ada());
    let existing =
        create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: false }).await?;

    app.get("/auth/github/callback").await.assert_redirect_to("/");
    assert_eq!(identities_of(existing.id).await?, 1);
    assert_eq!(db::query!("SELECT count(*) FROM waitlist").scalar::<i64>().await?, Some(0));
    Ok(())
}

#[laravel::test]
async fn signing_out_from_another_site_is_refused(app: Application) -> laravel::Result<()> {
    let _github = github();
    let _social = social::fake().with(Provider::GITHUB, ada());
    let signed_in = app.get("/auth/github/callback").await;
    // A form on another site posting to /auth/logout: no same-origin Sec-Fetch-Site and no CSRF token
    app.post("/auth/logout")
        .with_cookies_from(&signed_in)
        .header("sec-fetch-site", "cross-site")
        .header("content-type", "application/x-www-form-urlencoded")
        .await
        .assert_status(419);
    app.get("/auth/session").with_cookies_from(&signed_in).await.assert_json_path("signed_in", true);
    // From the app itself it works
    app.post("/auth/logout").with_cookies_from(&signed_in).header("sec-fetch-site", "same-origin").await.assert_ok();
    Ok(())
}

fn with_site() -> Application {
    app::testing::configure().with_env("FLEETLAYER_SITE_URL", "https://fleetlayer.test").create()
}

#[laravel::test(app = with_site)]
async fn the_session_answers_cors_for_the_site_alone(app: Application) {
    let site = app.get("/auth/session").header("origin", "https://fleetlayer.test").await;
    site.assert_ok().assert_header("access-control-allow-origin", "https://fleetlayer.test");
    site.assert_header("access-control-allow-credentials", "true");
    let outside = app.get("/auth/session").header("origin", "https://evil.example").await;
    outside.assert_ok().assert_header_missing("access-control-allow-origin");
}

fn with_github() -> Application {
    app::testing::configure().with_envs([("GITHUB_CLIENT_ID", "id"), ("GITHUB_CLIENT_SECRET", "secret")]).create()
}

#[laravel::test(app = with_github)]
async fn providers_are_the_configured_forges(app: Application) {
    app.get("/auth/providers")
        .await
        .assert_ok()
        .assert_json(json!({ "forges": ["github"], "email": true, "dev_login": false }));
}

fn with_site_and_app() -> Application {
    app::testing::configure()
        .with_envs([
            ("FLEETLAYER_SITE_URL", "https://fleetlayer.test"),
            ("FLEETLAYER_APP_URL", "https://app.fleetlayer.test"),
        ])
        .create()
}

#[laravel::test(app = with_site_and_app)]
async fn the_sites_hint_follows_the_session(app: Application) -> laravel::Result<()> {
    // A hint left over from a session that has gone is cleared; no hint and no session sends none.
    app.get("/auth/session").cookie("fl_signed_in", "1").await.assert_ok().assert_cookie_expired("fl_signed_in");
    app.get("/auth/session").await.assert_ok().assert_cookie_missing("fl_signed_in");
    let ada = create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: false }).await?;
    let renewed = app.get("/auth/session").acting_as(&ada).await;
    renewed.assert_ok().assert_cookie("fl_signed_in", "1");
    assert!(
        renewed
            .headers()
            .get_all("set-cookie")
            .iter()
            .any(|v| v.to_str().unwrap_or("").contains("Domain=fleetlayer.test")),
        "shared with the site's domain"
    );
    app.post("/auth/logout")
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_ok()
        .assert_cookie_expired("fl_signed_in");
    Ok(())
}

fn with_github_id_only() -> Application {
    app::testing::configure().with_envs([("GITHUB_CLIENT_ID", "id")]).create()
}

#[laravel::test(app = with_github_id_only)]
async fn a_forge_without_its_secret_is_not_offered(app: Application) {
    app.get("/auth/providers")
        .await
        .assert_ok()
        .assert_json(json!({ "forges": [], "email": true, "dev_login": false }));
}

fn dev_login() -> Application {
    app::testing::configure().with_env("FLEETLAYER_DEV_LOGIN", "true").create()
}

/// The development sign-in, for local work and CI's screenshots: signs in by email (making the account), posted
/// without a browser's same-origin header; the providers say it's there. Off unless FLEETLAYER_DEV_LOGIN is set.
#[laravel::test(app = dev_login)]
async fn the_development_sign_in_signs_in_by_email(app: Application) -> laravel::Result<()> {
    app.get("/auth/providers").await.assert_ok().assert_json_path("dev_login", true);
    let signed_in = app.post("/auth/dev-login").json(json!({ "email": "Owner@Fleetlayer.test" })).await;
    signed_in.assert_ok().assert_json_path("ok", true);
    let user = User::first_where(User::email.eq("owner@fleetlayer.test")).await?.expect("the account made");
    assert!(user.email_verified_at.is_some());
    app.get("/api/ui/me").acting_as(&user).await.assert_ok();
    app.post("/auth/dev-login").json(json!({ "email": "not an email" })).await.assert_status(422);
    Ok(())
}

#[laravel::test]
async fn the_development_sign_in_is_off_without_its_flag(app: Application) -> laravel::Result<()> {
    app.get("/auth/providers").await.assert_ok().assert_json_path("dev_login", false);
    // No such route: only the sign-in start, GET /auth/{forge}, matches the path
    app.post("/auth/dev-login").json(json!({ "email": "owner@fleetlayer.test" })).await.assert_status(405);
    assert_eq!(User::query().count().await?, 0);
    Ok(())
}

fn three_hosts() -> Application {
    app::testing::configure()
        .with_envs([
            ("FLEETLAYER_SITE_URL", "https://fleetlayer.test"),
            ("FLEETLAYER_APP_URL", "https://app.fleetlayer.test"),
            ("FLEETLAYER_API_URL", "https://api.fleetlayer.test"),
        ])
        .create()
}

/// With the three hosts, as production runs: the site's "Sign in with GitHub" goes to the app's sign-in, and the
/// person lands on the app's `/` (their organizations), never back on the site (3 Dec 2026: the app's `/` looked for a
/// session cookie by a name the framework doesn't use, so every signed-in visit bounced to the landing page).
#[laravel::test(app = three_hosts)]
async fn signing_in_from_the_site_lands_in_the_app(app: Application) -> laravel::Result<()> {
    let _github = github();
    let _social = social::fake().with(Provider::GITHUB, ada());
    let host = "app.fleetlayer.test";

    let start = app.get("/auth/github").header("host", host).await;
    start.assert_redirect();
    let done = app.get("/auth/github/callback").header("host", host).with_cookies_from(&start).await;
    done.assert_redirect_to("/");
    // The app's front page, signed in: the app itself, not the landing page
    let front = app.get("/").header("host", host).with_cookies_from(&done).await;
    front.assert_ok();
    assert!(front.headers().get("location").is_none(), "no redirect to the site");
    app.get("/auth/session").header("host", host).with_cookies_from(&done).await.assert_json_path("signed_in", true);
    // Signed out, the app's front page is the waitlist
    app.get("/").header("host", host).await.assert_ok().assert_see("Join the waitlist");
    Ok(())
}

/// Signing out on the app lands on the signed-out front page: the app's `/` reads the session, and signing out leaves a
/// new, signed-out one behind, so the cookie being there means nothing.
#[laravel::test(app = three_hosts)]
async fn signing_out_lands_on_the_signed_out_front_page(app: Application) -> laravel::Result<()> {
    let _github = github();
    let _social = social::fake().with(Provider::GITHUB, ada());
    let host = "app.fleetlayer.test";

    let done = app.get("/auth/github/callback").header("host", host).await;
    app.get("/").header("host", host).with_cookies_from(&done).await.assert_ok();
    let out = app
        .post("/auth/logout")
        .header("host", host)
        .header("sec-fetch-site", "same-origin")
        .with_cookies_from(&done)
        .await;
    out.assert_ok();
    // The browser keeps the session cookie the sign-out answered with
    let front = app.get("/").header("host", host).with_cookies_from(&done).with_cookies_from(&out).await;
    front.assert_ok().assert_see("Join the waitlist");
    app.get("/auth/session")
        .header("host", host)
        .with_cookies_from(&done)
        .with_cookies_from(&out)
        .await
        .assert_json_path("signed_in", false);
    Ok(())
}

/// A signed-out request the app's page made to its API never becomes the page sign-in returns to: signing in from the
/// site lands on the app's `/` (3 Dec 2026: the page's `GET /api/ui/me`, sent without asking for JSON, was redirected
/// to sign in and remembered, and signing in from the site then landed on its JSON).
#[laravel::test(app = three_hosts)]
async fn signing_in_never_returns_to_an_api_path(app: Application) -> laravel::Result<()> {
    let _github = github();
    let _social = social::fake().with(Provider::GITHUB, ada());
    let host = "app.fleetlayer.test";

    // As the page's client asked before it sent Accept: a browser-looking request, which Laravel redirects to sign in
    let me = app.get("/api/ui/me").header("host", host).header("accept", "text/html").await;
    let start = app.get("/auth/github").header("host", host).with_cookies_from(&me).await;
    start.assert_redirect();
    let done =
        app.get("/auth/github/callback").header("host", host).with_cookies_from(&me).with_cookies_from(&start).await;
    done.assert_redirect_to("/");
    app.get("/").header("host", host).with_cookies_from(&done).await.assert_ok();
    Ok(())
}

fn github_configured() -> Application {
    app::testing::configure()
        .with_env("GITHUB_CLIENT_ID", "test-id")
        .with_env("GITHUB_CLIENT_SECRET", "test-secret")
        .create()
}

/// The probe of 24 Dec 2026 (sc-13418): anyone can visit the callback with an `error` of their choosing. It's the
/// visitor's outcome, so they get the 400 page, which never repeats their text, and the server reports nothing (a 5xx
/// is what reaches Sentry).
#[laravel::test(app = github_configured)]
async fn a_callback_error_anyone_can_send_is_refused_without_a_report(app: Application) -> laravel::Result<()> {
    for query in
        ["error=bad_thing&error_description=%3Cscript%3Ealert(1)%3C%2Fscript%3E", "error=foo", "error=server_error"]
    {
        let r = app.get(format!("/auth/github/callback?{query}")).await;
        r.assert_status(400)
            .assert_see("The sign-in didn't finish")
            .assert_dont_see("alert(1)")
            .assert_dont_see("bad_thing");
    }
    // Cancelled at GitHub: back where they started, as before
    app.get("/auth/github/callback?error=access_denied").await.assert_redirect_to("/");
    Ok(())
}
