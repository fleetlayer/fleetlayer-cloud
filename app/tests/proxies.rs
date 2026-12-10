//! Behind the trusted proxies (`FLEETLAYER_TRUSTED_PROXIES`, Envoy's nodes in production), a request's address is the
//! right-most `X-Forwarded-For` entry that isn't a trusted proxy: the client Cloudflare appended, never an address the
//! client sent itself. The waitlist's rate limits key on it, so rotating a forged first entry doesn't dodge them, and
//! an IPv6 client is counted by its /64, so rotating addresses within one site doesn't either (sc-12240).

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

/// `POST /waitlist/join` from fleetlayer.ai's homepage, its honeypot filled so nothing is kept or sent: the limit
/// counts it all the same.
async fn join_in_one_step(app: &Application, forwarded: &str) -> laravel::testing::TestResponse {
    app.post("/waitlist/join")
        .with_ip([10, 42, 0, 5])
        .header("x-forwarded-for", forwarded)
        .header("content-type", "application/json")
        .body(r#"{"email":"someone@example.com","website":"a bot"}"#)
        .await
}

#[laravel::test]
async fn the_one_step_join_keys_on_the_client_the_proxy_appended(app: Application) -> laravel::Result<()> {
    let client = "198.51.100.90";
    for n in 0..5 {
        join_in_one_step(&app, &format!("1.2.3.{n}, {client}")).await.assert_status(202);
    }
    join_in_one_step(&app, &format!("9.9.9.9, {client}")).await.assert_status(429);
    // Another visitor through the same Envoy isn't held back by the first one's tries.
    join_in_one_step(&app, "1.2.3.4, 198.51.100.91").await.assert_status(202);
    Ok(())
}

#[laravel::test]
async fn an_ipv6_client_is_counted_by_its_slash_64(app: Application) -> laravel::Result<()> {
    for n in 0..5 {
        // A new address within the same /64 every time.
        join_in_one_step(&app, &format!("2001:db8:aa:1::{:x}", n + 1)).await.assert_status(202);
    }
    join_in_one_step(&app, "2001:db8:aa:1:ffff::9").await.assert_status(429);
    join(&app, "2001:db8:aa:1::77", 7).await.assert_status(429);
    // The next /64 over is someone else.
    join_in_one_step(&app, "2001:db8:aa:2::1").await.assert_status(202);
    Ok(())
}
