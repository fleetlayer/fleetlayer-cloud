//! Routing by hostname: with the three hosts configured, each serves only its own paths.

use laravel::testing::prelude::*;

fn hosts() -> Application {
    app::testing::configure()
        .with_envs([
            ("FLEETLAYER_SITE_URL", "https://fleetlayer.test"),
            ("FLEETLAYER_APP_URL", "https://app.fleetlayer.test"),
            ("FLEETLAYER_API_URL", "https://api.fleetlayer.test"),
        ])
        .create()
}

#[laravel::test(app = hosts)]
async fn each_host_serves_only_its_own_paths(app: Application) {
    app.get("/api/v1/version").header("host", "api.fleetlayer.test").await.assert_ok();
    app.get("/api/v1/version")
        .header("host", "app.fleetlayer.test")
        .await
        .assert_status(404)
        .assert_see("nothing here");
    app.get("/auth/session").header("host", "api.fleetlayer.test").await.assert_status(404);
    app.get("/auth/session").header("host", "app.fleetlayer.test").await.assert_ok();
    app.get("/up").header("host", "api.fleetlayer.test").await.assert_ok();
    // The app's front page shows a visitor without a session the waitlist
    app.get("/").header("host", "app.fleetlayer.test").await.assert_ok().assert_see("Join the waitlist");
    app.get("/waitlist").header("host", "api.fleetlayer.test").await.assert_status(404);
    // Encoded, doubled or upper-case paths can't reach the API through the app host
    for odd in ["/%61pi/v1/version", "//api/v1/version", "/API/v1/version"] {
        app.get(odd).header("host", "app.fleetlayer.test").await.assert_status(404);
    }
    // Outside production, any other host (a dev server's address) gets every path
    app.get("/api/v1/version").header("host", "10.0.0.7").await.assert_ok();
}

#[laravel::test(app = hosts)]
async fn the_app_host_says_who_to_tell_about_a_vulnerability(app: Application) {
    app.get("/.well-known/security.txt")
        .header("host", "app.fleetlayer.test")
        .await
        .assert_ok()
        .assert_header_contains("content-type", "text/plain")
        .assert_see("Contact: mailto:security@fleetlayer.ai")
        .assert_see("Canonical: https://app.fleetlayer.ai/.well-known/security.txt");
    app.get("/.well-known/security.txt").header("host", "api.fleetlayer.test").await.assert_status(404);
}

/// The app in production, without the test database (nothing here needs it, and tests only refresh one in testing).
fn in_production() -> laravel::foundation::ApplicationBuilder {
    in_production_with_no_sign_ups_setting().with_env("FLEETLAYER_WAITLIST", "true")
}

fn in_production_with_no_sign_ups_setting() -> laravel::foundation::ApplicationBuilder {
    app::configure().for_testing(env!("CARGO_MANIFEST_DIR")).with_envs([
        ("APP_ENV", "production"),
        ("SESSION_DRIVER", "memory"),
        ("CACHE_STORE", "memory"),
        ("QUEUE_CONNECTION", "sync"),
        ("DB_CONNECTION", "pgsql"),
        ("DATABASE_URL", app::testing::database_url().as_str()),
        ("GITHUB_CLIENT_ID", "Iv1.test"),
        ("GITHUB_CLIENT_SECRET", "github-test-secret"),
        ("FLEETLAYER_STRIPE_SECRET_KEY", "rk_live_test"),
        ("FLEETLAYER_STRIPE_WEBHOOK_SECRET", "whsec_test"),
        ("FLEETLAYER_POSTMARK_SERVER_TOKEN", "postmark-test-token"),
    ])
}

fn production() -> Application {
    in_production()
        .with_envs([
            ("FLEETLAYER_SITE_URL", "https://fleetlayer.test"),
            ("FLEETLAYER_APP_URL", "https://app.fleetlayer.test"),
            ("FLEETLAYER_API_URL", "https://api.fleetlayer.test"),
        ])
        .create()
}

#[tokio::test(flavor = "multi_thread")]
async fn in_production_an_unknown_host_reaches_only_health() {
    let app = production();
    app.boot().await.expect("it boots");
    app.get("/up").header("host", "10.0.0.7").await.assert_ok();
    for path in ["/api/v1/version", "/auth/session", "/waitlist", "/", "/%61pi/v1/version"] {
        app.get(path).header("host", "10.0.0.7").await.assert_status(404);
    }
    app.get("/api/v1/version").header("host", "api.fleetlayer.test").await.assert_ok();
}

fn misconfigured() -> laravel::foundation::ApplicationBuilder {
    in_production().with_envs([
        ("FLEETLAYER_SITE_URL", "https://fleetlayer.test"),
        ("FLEETLAYER_APP_URL", "app.fleetlayer.test"),
        ("FLEETLAYER_API_URL", "https://api.fleetlayer.test"),
    ])
}

#[tokio::test]
async fn production_doesnt_boot_with_a_host_url_that_names_no_host() {
    let app = misconfigured().create();
    let booted = app.boot().await;
    assert!(booted.is_err(), "a bare app.fleetlayer.test would route nothing to the app");
}

/// Production says whether sign-ups are open: without FLEETLAYER_WAITLIST it refuses to boot, so a dropped setting is
/// caught at deploy time instead of opening sign-ups (3 Dec 2026).
#[tokio::test]
async fn production_doesnt_boot_without_saying_whether_sign_ups_are_open() {
    let error = in_production_with_no_sign_ups_setting().create().boot().await.expect_err("no FLEETLAYER_WAITLIST");
    assert!(error.to_string().contains("FLEETLAYER_WAITLIST is required in production, but isn't set"), "{error}");
    in_production_with_no_sign_ups_setting()
        .with_env("FLEETLAYER_WAITLIST", "false")
        .create()
        .boot()
        .await
        .expect("open, explicitly");
}

/// Every host is trusted (Laravel's TrustHosts would refuse the API host), so nothing may build a URL from a
/// forged Host header: in production such a request reaches nothing that builds one (sign-in's callback, the device
/// code, redirects), and nothing it gets back names the forged host.
#[tokio::test(flavor = "multi_thread")]
async fn a_forged_host_gets_no_url_with_its_name() {
    let app = production();
    app.boot().await.expect("it boots");
    let paths = [
        "/",
        "/up",
        "/auth/github",
        "/auth/github/callback",
        "/auth/session",
        "/login",
        "/waitlist",
        "/waitlist/confirm?token=x",
        "/api/v1/version",
        "/account",
    ];
    for path in paths {
        let response = app.get(path).header("host", "evil.example").await;
        let headers = format!("{:?}", response.headers());
        assert!(!headers.contains("evil.example"), "{path}: {headers}");
        assert!(!response.text().contains("evil.example"), "{path}");
        if path != "/up" {
            response.assert_status(404);
        }
    }
    let device = app.post("/api/v1/device/code").header("host", "evil.example").json(json!({})).await;
    device.assert_status(404);
}

/// A self-hosted Fleetlayer on one host: none of the three URLs set, so it boots, and any Host gets every path.
#[tokio::test(flavor = "multi_thread")]
async fn one_host_serves_everything_in_production() {
    let app = in_production().with_env("APP_URL", "https://fleetlayer.example.com").create();
    app.boot().await.expect("it boots on one host");
    app.get("/api/v1/version").header("host", "fleetlayer.example.com").await.assert_ok();
    app.get("/auth/session").header("host", "10.0.0.7").await.assert_ok();
}

#[tokio::test]
async fn production_doesnt_boot_with_only_some_host_urls() {
    let app = in_production()
        .with_envs([
            ("FLEETLAYER_APP_URL", "https://app.fleetlayer.test"),
            ("FLEETLAYER_API_URL", "https://api.fleetlayer.test"),
        ])
        .create();
    assert!(app.boot().await.is_err(), "the site's paths would be on every host");
}

#[laravel::test(app = hosts)]
async fn every_response_carries_the_security_headers(app: Application) {
    let response = app.get("/api/v1/version").header("host", "api.fleetlayer.test").await;
    response
        .assert_ok()
        .assert_header("x-content-type-options", "nosniff")
        .assert_header("x-frame-options", "DENY")
        .assert_header("referrer-policy", "strict-origin-when-cross-origin")
        .assert_header_contains("content-security-policy", "frame-ancestors 'none'");
    // A 404 from the host check too
    app.get("/api/v1/version")
        .header("host", "app.fleetlayer.test")
        .await
        .assert_status(404)
        .assert_header("x-frame-options", "DENY");
}

/// The end-to-end tests' stand-ins for Postmark and Stripe can't be set in production (or anything that isn't local or
/// testing): every email, sign-in links included, or every Stripe call with its key, would go to them.
#[tokio::test(flavor = "multi_thread")]
async fn production_refuses_the_stand_ins() {
    let hosts = [
        ("FLEETLAYER_SITE_URL", "https://fleetlayer.test"),
        ("FLEETLAYER_APP_URL", "https://app.fleetlayer.test"),
        ("FLEETLAYER_API_URL", "https://api.fleetlayer.test"),
    ];
    let stand_ins = [
        ("FLEETLAYER_POSTMARK_API_URL", "http://127.0.0.1:5161/postmark"),
        ("FLEETLAYER_STRIPE_API_URL", "http://127.0.0.1:5161/stripe/v1"),
    ];
    for (name, url) in stand_ins {
        for env in ["production", "staging", "prod"] {
            let app = in_production().with_envs(hosts).with_env("APP_ENV", env).with_env(name, url).create();
            let refused = format!("{:?}", app.boot().await.expect_err("it doesn't boot with a stand-in set"));
            assert!(refused.contains(&format!("{name} is set with APP_ENV={env}")), "{name}, {env}: {refused}");
        }
        // An empty value is no stand-in
        in_production().with_envs(hosts).with_env(name, " ").create().boot().await.expect("it boots");
    }
}

/// The development sign-in can't exist in production: production won't boot with FLEETLAYER_DEV_LOGIN on, and without it the
/// route isn't there (a 405: only GET /auth/{forge} matches the path) and the providers don't offer it.
#[tokio::test(flavor = "multi_thread")]
async fn production_has_no_development_sign_in() {
    let hosts = [
        ("FLEETLAYER_SITE_URL", "https://fleetlayer.test"),
        ("FLEETLAYER_APP_URL", "https://app.fleetlayer.test"),
        ("FLEETLAYER_API_URL", "https://api.fleetlayer.test"),
    ];
    let flagged = in_production().with_envs(hosts).with_env("FLEETLAYER_DEV_LOGIN", "true").create();
    let refused = flagged.boot().await.expect_err("production doesn't boot with FLEETLAYER_DEV_LOGIN on");
    assert!(format!("{refused:?}").contains("FLEETLAYER_DEV_LOGIN"), "{refused:?}");
    // A misspelt environment counts as production: the development sign-in runs only in local and testing
    let misspelt =
        in_production().with_envs(hosts).with_env("APP_ENV", "prod").with_env("FLEETLAYER_DEV_LOGIN", "true").create();
    let refused = misspelt.boot().await.expect_err("APP_ENV=prod doesn't boot with FLEETLAYER_DEV_LOGIN on");
    assert!(format!("{refused:?}").contains("APP_ENV=prod"), "{refused:?}");

    let app = in_production().with_envs(hosts).create();
    app.boot().await.expect("it boots");
    let host = "app.fleetlayer.test";
    app.get("/auth/providers").header("host", host).await.assert_ok().assert_json_path("dev_login", false);
    app.post("/auth/dev-login")
        .header("host", host)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "email": "owner@fleetlayer.test" }))
        .await
        // No such route: only the sign-in start, GET /auth/{forge}, matches the path
        .assert_status(405);
}

#[tokio::test(flavor = "multi_thread")]
async fn production_needs_github_stripe_and_email_configured() {
    let hosts = [
        ("FLEETLAYER_SITE_URL", "https://fleetlayer.test"),
        ("FLEETLAYER_APP_URL", "https://app.fleetlayer.test"),
        ("FLEETLAYER_API_URL", "https://api.fleetlayer.test"),
    ];
    // The cutover's mistake: the GitHub settings empty, as an optional secret key that doesn't exist leaves them.
    // Production doesn't start, and lists every setting it needs at once (app/src/config.rs).
    let unset = in_production().with_envs(hosts).with_envs([("GITHUB_CLIENT_ID", ""), ("GITHUB_CLIENT_SECRET", "")]);
    let message = unset.create().boot().await.expect_err("production doesn't start without GitHub").to_string();
    assert!(message.contains("GITHUB_CLIENT_ID is required in production, but isn't set"), "{message}");
    assert!(message.contains("GITHUB_CLIENT_SECRET is required in production, but isn't set"), "{message}");

    // Postmark the same way
    for name in ["FLEETLAYER_POSTMARK_SERVER_TOKEN"] {
        let refused = in_production().with_envs(hosts).with_env(name, "").create().boot().await;
        let message = refused.expect_err("production doesn't start without it").to_string();
        assert!(message.contains(&format!("{name} is required in production")), "{name}: {message}");
    }
    // Stripe is optional: without it the app runs without billing
    let unbilled = in_production()
        .with_envs(hosts)
        .with_envs([("FLEETLAYER_STRIPE_SECRET_KEY", ""), ("FLEETLAYER_STRIPE_WEBHOOK_SECRET", "")]);
    unbilled.create().boot().await.expect("production starts without Stripe");

    let app = in_production().with_envs(hosts).create();
    app.boot().await.expect("it boots with them all");
    app.get("/auth/providers")
        .header("host", "app.fleetlayer.test")
        .await
        .assert_ok()
        .assert_json_path("forges.0", "github");
}
