//! The React app's pages: any page path gets public/index.html (in tests, the committed stand-in); a missing file, an
//! API path, or a POST doesn't.

use laravel::testing::prelude::*;

#[laravel::test]
async fn client_side_routes_get_the_app(app: Application) {
    app.get("/docspring/billing")
        .await
        .assert_ok()
        .assert_see("<title>Fleetlayer</title>")
        .assert_header("cache-control", "no-cache");
    app.get("/logo.png").await.assert_status(404);
    app.get("/api/ui/nothing-here")
        .header("accept", "application/json")
        .await
        .assert_status(404)
        .assert_header_contains("content-type", "application/json");
    app.post("/docspring/billing").header("sec-fetch-site", "same-origin").await.assert_status(404);
}

fn hosts() -> Application {
    app::testing::configure()
        .with_envs([
            ("FLEETLAYER_SITE_URL", "https://fleetlayer.test"),
            ("FLEETLAYER_APP_URL", "https://app.fleetlayer.test"),
            ("FLEETLAYER_API_URL", "https://api.fleetlayer.test"),
        ])
        .create()
}

/// Only the app host serves the app; another host's unknown paths are a 404, and every page is checked again.
#[laravel::test(app = hosts)]
async fn only_the_app_host_serves_the_app(app: Application) {
    app.get("/acme").header("host", "app.fleetlayer.test").await.assert_ok().assert_header("cache-control", "no-cache");
    app.get("/acme").header("host", "fleetlayer.test").await.assert_status(404);
    app.get("/webhooks/unknown").header("host", "api.fleetlayer.test").await.assert_status(404);
}
