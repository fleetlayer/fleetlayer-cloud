//! Behind the trusted proxies (`FLEETLAYER_TRUSTED_PROXIES`, Envoy's nodes in production), a request's address is the
//! right-most `X-Forwarded-For` entry that isn't a trusted proxy: the client Cloudflare appended, never an address the
//! client sent itself. The waitlist's rate limit keys on it, so rotating a forged first entry doesn't dodge the limit.

use laravel::testing::prelude::*;

async fn join(app: &Application, forwarded: &str, n: usize) -> laravel::testing::TestResponse {
    app.post("/waitlist")
        .with_ip([10, 42, 0, 5])
        .header("x-forwarded-for", forwarded)
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!("email=person{n}%40example.com"))
        .await
}

#[laravel::test]
async fn a_client_cant_choose_its_rate_limit_key_with_its_own_x_forwarded_for(app: Application) -> laravel::Result<()> {
    let client = "198.51.100.77";
    for n in 0..5 {
        // A forged first entry, different every time; the proxy appended the real client after it.
        join(&app, &format!("1.2.3.{n}, {client}"), n).await.assert_redirect_to("/waitlist/sent");
    }
    join(&app, &format!("9.9.9.9, {client}"), 5).await.assert_status(429);
    // Another client behind the same proxy has its own limit.
    join(&app, "1.2.3.4, 198.51.100.78", 6).await.assert_redirect_to("/waitlist/sent");
    Ok(())
}
