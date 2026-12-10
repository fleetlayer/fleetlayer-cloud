//! Joining in one step from fleetlayer.ai (`POST /waitlist/join`): the same answer for every well-formed address,
//! CORS for the listed origins alone, a form post sent back to the page, the already-confirmed email, the survey after
//! confirming, and the weekly counts staff see.

use app::models::User;
use axum::http::Method;
use laravel::db;
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::json;

const SITE: &str = "https://fleetlayer.ai";

fn site() -> Application {
    app::testing::configure()
        .with_env("FLEETLAYER_WAITLIST_ORIGINS", "https://fleetlayer.ai,http://10.5.7.37:*")
        .with_env("FLEETLAYER_SITE_URL", SITE)
        .create()
}

async fn join_json(app: &Application, origin: Option<&str>, body: serde_json::Value) -> TestResponse {
    let request = app.post("/waitlist/join").header("content-type", "application/json");
    let request = match origin {
        Some(o) => request.header("origin", o),
        None => request,
    };
    request.json(body).await
}

async fn join_form(app: &Application, origin: Option<&str>, body: &str) -> TestResponse {
    let request = app.post("/waitlist/join").header("content-type", "application/x-www-form-urlencoded");
    let request = match origin {
        Some(o) => request.header("origin", o),
        None => request,
    };
    request.body(body.to_string()).await
}

/// Emails of `kind` to `email`, and the newest one's token.
async fn mail(kind: &str, email: &str) -> laravel::Result<(i64, Option<String>)> {
    let (kind, email) = (kind.to_string(), email.to_string());
    let count: Option<i64> =
        db::query!("SELECT count(*) FROM emails WHERE kind = {kind} AND recipient = {email}").scalar().await?;
    let url: Option<String> = db::query!(
        "SELECT data::text FROM emails WHERE kind = {kind} AND recipient = {email} ORDER BY id DESC LIMIT 1"
    )
    .scalar()
    .await?;
    let token =
        url.and_then(|d| d.split("t=").nth(1).map(|t| t.chars().take_while(char::is_ascii_alphanumeric).collect()));
    Ok((count.unwrap_or(0), token))
}

#[laravel::test(app = site)]
async fn a_new_address_joins_with_one_post_from_the_site(app: Application) -> laravel::Result<()> {
    // The browser's preflight, for the listed origin alone
    app.request(Method::OPTIONS, "/waitlist/join")
        .header("origin", SITE)
        .header("access-control-request-method", "POST")
        .await
        .assert_status(204)
        .assert_header("access-control-allow-origin", SITE)
        .assert_header("access-control-allow-methods", "POST");
    let other = app
        .request(Method::OPTIONS, "/waitlist/join")
        .header("origin", "https://evil.example")
        .header("access-control-request-method", "POST")
        .await;
    assert!(other.header("access-control-allow-origin").is_none());

    join_json(&app, Some(SITE), json!({ "email": " Ada@Example.com ", "audience": "team", "website": "" }))
        .await
        .assert_status(202)
        .assert_header("access-control-allow-origin", SITE)
        .assert_json_path("message", "Check your inbox: we've sent you a link to confirm your address.");
    let use_case: Option<String> =
        db::query!("SELECT use_case FROM waitlist WHERE email = 'ada@example.com'").scalar().await?.flatten();
    assert_eq!(use_case.as_deref(), Some("team"));
    assert_eq!(mail("waitlist_confirm", "ada@example.com").await?.0, 1);
    // No session or cookie for a post from another site
    let again =
        join_json(&app, Some("http://10.5.7.37:5173"), json!({ "email": "ada@example.com", "audience": null })).await;
    again.assert_status(202).assert_header("access-control-allow-origin", "http://10.5.7.37:5173");
    assert!(again.header("set-cookie").is_none(), "no cookie");
    assert_eq!(mail("waitlist_confirm", "ada@example.com").await?.0, 1, "one confirmation in ten minutes");
    Ok(())
}

#[laravel::test(app = site)]
async fn a_bad_address_a_bot_and_another_site_are_each_answered(app: Application) -> laravel::Result<()> {
    join_json(&app, Some(SITE), json!({ "email": "not an address" }))
        .await
        .assert_status(422)
        .assert_json_path("message", "That address doesn't look right.");
    join_json(&app, Some(SITE), json!({ "email": "  " }))
        .await
        .assert_status(422)
        .assert_json_path("message", "Enter your email address.");
    join_json(&app, Some(SITE), json!({ "email": "bot@example.com", "website": "http://spam.example" }))
        .await
        .assert_status(202);
    join_json(&app, Some("https://evil.example"), json!({ "email": "eve@example.com" })).await.assert_status(403);
    let kept: Option<i64> = db::query!("SELECT count(*) FROM waitlist").scalar().await?;
    assert_eq!(kept, Some(0), "nothing kept");
    // Not a browser: no Origin, the same as a form post
    join_json(&app, None, json!({ "email": "cli@example.com" })).await.assert_status(202);
    Ok(())
}

#[laravel::test(app = site)]
async fn a_form_post_goes_back_to_the_page(app: Application) -> laravel::Result<()> {
    join_form(&app, Some(SITE), "email=grace%40example.com&audience=own&website=")
        .await
        .assert_status(303)
        .assert_header("location", "https://fleetlayer.ai/?waitlist=sent#waitlist");
    join_form(&app, Some("http://10.5.7.37:4321"), "email=nope")
        .await
        .assert_status(303)
        .assert_header("location", "http://10.5.7.37:4321/?waitlist=invalid#waitlist");
    // No Origin: the site
    join_form(&app, None, "email=alan%40example.com")
        .await
        .assert_status(303)
        .assert_header("location", "https://fleetlayer.ai/?waitlist=sent#waitlist");
    for n in 0..2 {
        join_form(&app, Some(SITE), &format!("email=p{n}%40example.com")).await.assert_status(303);
    }
    // Five tries from one network in ten minutes, then the page says to wait
    join_form(&app, Some(SITE), "email=late%40example.com")
        .await
        .assert_status(303)
        .assert_header("location", "https://fleetlayer.ai/?waitlist=busy#waitlist");
    join_json(&app, Some(SITE), json!({ "email": "late@example.com" }))
        .await
        .assert_status(429)
        .assert_header("retry-after", "600")
        .assert_header("access-control-allow-origin", SITE)
        .assert_json_path(
            "message",
            "We've had a lot of sign-ups from your network just now. Try again in a few minutes.",
        );
    let late: Option<i64> =
        db::query!("SELECT count(*) FROM waitlist WHERE email = 'late@example.com'").scalar().await?;
    assert_eq!(late, Some(0));
    Ok(())
}

async fn confirm(app: &Application, email: &str) -> laravel::Result<String> {
    let token = mail("waitlist_confirm", email).await?.1.expect("a confirmation");
    app.post("/waitlist/confirm")
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!("t={token}"))
        .await
        .assert_ok()
        .assert_see("How do you run your agents today?");
    Ok(token)
}

#[laravel::test(app = site)]
async fn a_confirmed_address_hears_it_is_on_the_list_and_answers_the_survey(app: Application) -> laravel::Result<()> {
    join_json(&app, Some(SITE), json!({ "email": "ada@example.com", "audience": "team" })).await.assert_status(202);
    let first = confirm(&app, "ada@example.com").await?;
    let use_case = || async { db::query!("SELECT use_case FROM waitlist").scalar::<Option<String>>().await };

    // The survey, saved against the confirmed address; no choice of who it's for leaves the homepage's
    app.post("/waitlist/about")
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!("t={first}&note=%20tmux%20on%20a%20homelab%20&handle=%40ada"))
        .await
        .assert_ok()
        .assert_see("Thanks for telling us");
    let row = db::query!("SELECT note, handle FROM waitlist").select_one().await?.unwrap();
    let (note, handle): (Option<String>, Option<String>) = (row.try_get("note")?, row.try_get("handle")?);
    assert_eq!((note.as_deref(), handle.as_deref()), (Some("tmux on a homelab"), Some("@ada")));
    assert_eq!(use_case().await?.flatten().as_deref(), Some("team"));
    // A choice made there replaces it
    app.post("/waitlist/about")
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!("t={first}&for=own&note=tmux%20on%20a%20homelab&handle=%40ada"))
        .await
        .assert_ok();
    assert_eq!(use_case().await?.flatten().as_deref(), Some("own"));

    // Joining again, once ten minutes have passed since the confirmation went: the same answer, and a short email
    // with fresh links that replace the old ones
    db::query!("UPDATE waitlist SET confirmation_sent_at = now() - interval '11 minutes'").update().await?;
    join_json(&app, Some(SITE), json!({ "email": "ada@example.com", "audience": "team" })).await.assert_status(202);
    let (sent, fresh) = mail("waitlist_already", "ada@example.com").await?;
    assert_eq!(sent, 1);
    let fresh = fresh.expect("a token");
    app.get(format!("/waitlist/leave?t={first}")).await.assert_status(404);
    app.get(format!("/waitlist/confirm?t={fresh}"))
        .await
        .assert_ok()
        .assert_see("tmux on a homelab")
        .assert_see("value=\"@ada\"")
        .assert_see("value=\"own\" checked");
    assert_eq!(use_case().await?.flatten().as_deref(), Some("own"), "someone typing the address changes nothing");
    // Ten minutes apart, and at most three emails in all
    join_json(&app, Some(SITE), json!({ "email": "ada@example.com" })).await.assert_status(202);
    assert_eq!(mail("waitlist_already", "ada@example.com").await?.0, 1);
    db::query!("UPDATE waitlist SET confirmation_sent_at = now() - interval '11 minutes'").update().await?;
    join_json(&app, Some(SITE), json!({ "email": "ada@example.com" })).await.assert_status(202);
    db::query!("UPDATE waitlist SET confirmation_sent_at = now() - interval '11 minutes'").update().await?;
    join_json(&app, Some(SITE), json!({ "email": "ada@example.com" })).await.assert_status(202);
    assert_eq!(mail("waitlist_already", "ada@example.com").await?.0, 2, "three emails to the address in all");

    // Leaving by the fresh link deletes the row and every waitlist email
    let newest = mail("waitlist_already", "ada@example.com").await?.1.expect("a token");
    app.post("/waitlist/leave")
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!("t={newest}"))
        .await
        .assert_ok();
    let left: Option<i64> = db::query!(
        "SELECT (SELECT count(*) FROM waitlist) + (SELECT count(*) FROM emails WHERE kind LIKE 'waitlist%')"
    )
    .scalar()
    .await?;
    assert_eq!(left, Some(0));
    Ok(())
}

#[laravel::test(app = site)]
async fn the_survey_needs_a_confirmed_address(app: Application) -> laravel::Result<()> {
    join_json(&app, Some(SITE), json!({ "email": "bea@example.com" })).await.assert_status(202);
    let token = mail("waitlist_confirm", "bea@example.com").await?.1.expect("a token");
    app.post("/waitlist/about")
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!("t={token}&note=hello"))
        .await
        .assert_status(404);
    let note: Option<String> = db::query!("SELECT note FROM waitlist").scalar().await?.flatten();
    assert_eq!(note, None);
    Ok(())
}

#[laravel::test(app = site)]
async fn staff_see_each_week_joined_against_confirmed(app: Application) -> laravel::Result<()> {
    for email in ["one@example.com", "two@example.com", "three@example.com"] {
        join_json(&app, Some(SITE), json!({ "email": email })).await.assert_status(202);
    }
    confirm(&app, "one@example.com").await?;
    // Pruning an unconfirmed address and leaving don't change what's been counted
    db::query!("UPDATE waitlist SET created_at = created_at - interval '8 days' WHERE email = 'three@example.com'")
        .update()
        .await?;
    app::waitlist::prune().await?;
    let staff =
        create!(User { pid: laravel::str::uuid7(), name: "Staff", email: "staff@example.com", staff: true }).await?;
    app.get("/api/ui/staff/waitlist")
        .acting_as(&staff)
        .await
        .assert_ok()
        .assert_json_path("total", 2)
        .assert_json_path("confirmed", 1)
        .assert_json_path("weeks.0.submitted", 3)
        .assert_json_path("weeks.0.confirmed", 1);
    Ok(())
}
