//! The waitlist: a join sends one confirmation (double opt-in), the link confirms or leaves, a bot's honeypot keeps
//! nothing, staff list and export it, and the prune drops what nobody confirmed.

use app::models::User;
use laravel::db;
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;

fn form(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(k, v)| format!("{k}={}", url::form_urlencoded::byte_serialize(v.as_bytes()).collect::<String>()))
        .collect::<Vec<_>>()
        .join("&")
}

async fn post(app: &Application, path: &str, fields: &[(&str, &str)]) -> TestResponse {
    app.post(path)
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(form(fields))
        .await
}

/// The token in the newest confirmation email to `email`.
async fn token_for(email: &str) -> laravel::Result<String> {
    let email = email.to_string();
    let url: Option<String> = db::query!(
        "SELECT data->'WaitlistConfirm'->>'confirm_url' FROM emails WHERE kind = 'waitlist_confirm' AND recipient = {email} \
         ORDER BY id DESC LIMIT 1"
    )
    .scalar()
    .await?;
    let url = url.expect("a confirmation email");
    Ok(url.split("t=").nth(1).expect("a token").to_string())
}

async fn count(sql_email: &str) -> laravel::Result<(i64, i64)> {
    let email = sql_email.to_string();
    let rows: Option<i64> = db::query!("SELECT count(*) FROM waitlist WHERE email = {email}").scalar().await?;
    let mails: Option<i64> =
        db::query!("SELECT count(*) FROM emails WHERE kind = 'waitlist_confirm' AND recipient = {email}")
            .scalar()
            .await?;
    Ok((rows.unwrap_or(0), mails.unwrap_or(0)))
}

#[laravel::test]
async fn the_front_page_shows_a_visitor_the_form(app: Application) {
    app.get("/?email=ada%40example.com&for=team&handle=%40ada")
        .await
        .assert_ok()
        .assert_see("Join the waitlist")
        .assert_see("value=\"ada@example.com\"")
        .assert_see("value=\"@ada\"")
        .assert_see("name=\"website\"");
}

#[laravel::test]
async fn a_join_is_confirmed_by_its_link_and_left_by_the_other(app: Application) -> laravel::Result<()> {
    post(
        &app,
        "/waitlist",
        &[("email", " Ada@Example.com "), ("for", "own"), ("note", "my homelab"), ("handle", "@ada")],
    )
    .await
    .assert_redirect_to("/waitlist/sent");
    assert_eq!(count("ada@example.com").await?, (1, 1));
    let (use_case, note, confirmed): (Option<String>, Option<String>, Option<bool>) = {
        let row = db::query!("SELECT use_case, note, confirmed_at IS NOT NULL AS c FROM waitlist")
            .select_one()
            .await?
            .unwrap();
        (row.try_get("use_case")?, row.try_get("note")?, row.try_get("c")?)
    };
    assert_eq!((use_case.as_deref(), note.as_deref(), confirmed), (Some("own"), Some("my homelab"), Some(false)));

    // Joining again straight away sends nothing more
    post(&app, "/waitlist", &[("email", "ada@example.com")]).await.assert_redirect_to("/waitlist/sent");
    assert_eq!(count("ada@example.com").await?, (1, 1));

    let token = token_for("ada@example.com").await?;
    // Opening the link only shows a button (mail scanners follow links)
    app.get(format!("/waitlist/confirm?t={token}")).await.assert_ok().assert_see("Confirm");
    let pending: Option<i64> = db::query!("SELECT count(confirmed_at) FROM waitlist").scalar().await?;
    assert_eq!(pending, Some(0));
    post(&app, "/waitlist/confirm", &[("t", &token)]).await.assert_ok().assert_see("is confirmed");
    let confirmed: Option<i64> = db::query!("SELECT count(confirmed_at) FROM waitlist").scalar().await?;
    assert_eq!(confirmed, Some(1));

    // A confirmed address isn't changed by someone typing it again
    post(&app, "/waitlist", &[("email", "ada@example.com"), ("note", "changed")])
        .await
        .assert_redirect_to("/waitlist/sent");
    let note: Option<String> = db::query!("SELECT note FROM waitlist").scalar().await?;
    assert_eq!(note.as_deref(), Some("my homelab"));

    app.get(format!("/waitlist/leave?t={token}")).await.assert_ok().assert_see("Leave the waitlist");
    post(&app, "/waitlist/leave", &[("t", &token)]).await.assert_ok().assert_see("You've left the waitlist");
    assert_eq!(count("ada@example.com").await?, (0, 0), "the row and its emails are gone");
    app.get(format!("/waitlist/confirm?t={token}")).await.assert_status(404);
    post(&app, "/waitlist/confirm", &[("t", "nonsense")]).await.assert_status(404);
    Ok(())
}

#[laravel::test]
async fn a_bad_address_shows_the_form_again_and_a_honeypot_keeps_nothing(app: Application) -> laravel::Result<()> {
    post(&app, "/waitlist", &[("email", "not an address"), ("note", "kept in the form")])
        .await
        .assert_status(422)
        .assert_see("doesn&#39;t look like an email address")
        .assert_see("kept in the form");
    post(&app, "/waitlist", &[("email", "bot@example.com"), ("website", "http://spam.example")])
        .await
        .assert_redirect_to("/waitlist/sent");
    assert_eq!(count("bot@example.com").await?, (0, 0));
    // A post from another site is refused
    app.post("/waitlist")
        .header("sec-fetch-site", "cross-site")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(form(&[("email", "eve@example.com")]))
        .await
        .assert_status(419);
    Ok(())
}

#[laravel::test]
async fn one_address_can_join_five_times_in_ten_minutes(app: Application) -> laravel::Result<()> {
    for n in 0..5 {
        post(&app, "/waitlist", &[("email", &format!("person{n}@example.com"))])
            .await
            .assert_redirect_to("/waitlist/sent");
    }
    post(&app, "/waitlist", &[("email", "person5@example.com")]).await.assert_status(429).assert_see("Too many tries");
    assert_eq!(count("person5@example.com").await?, (0, 0));
    Ok(())
}

#[laravel::test]
async fn staff_list_and_export_the_waitlist(app: Application) -> laravel::Result<()> {
    post(&app, "/waitlist", &[("email", "ada@example.com"), ("for", "team"), ("note", "=HYPERLINK(\"x\")")]).await;
    let staff =
        create!(User { pid: laravel::str::uuid7(), name: "Staff", email: "staff@example.com", staff: true }).await?;
    let someone =
        create!(User { pid: laravel::str::uuid7(), name: "Someone", email: "someone@example.com", staff: false })
            .await?;

    app.get("/api/ui/staff/waitlist")
        .acting_as(&staff)
        .await
        .assert_ok()
        .assert_json_path("total", 1)
        .assert_json_path("confirmed", 0)
        .assert_json_path("entries.0.email", "ada@example.com")
        .assert_json_path("entries.0.use_case", "team");
    let csv = app.get("/staff/waitlist.csv").acting_as(&staff).await;
    csv.assert_ok().assert_header_contains("content-type", "text/csv");
    assert!(csv.text().contains("ada@example.com"), "{}", csv.text());
    assert!(!csv.text().contains(",=HYPERLINK"), "a formula is made inert: {}", csv.text());

    app.get("/api/ui/staff/waitlist").acting_as(&someone).await.assert_status(404);
    app.get("/staff/waitlist.csv").acting_as(&someone).await.assert_status(404);
    app.get("/api/ui/staff/waitlist").header("accept", "application/json").await.assert_status(401);
    Ok(())
}

#[laravel::test]
async fn the_prune_drops_what_nobody_confirmed_in_a_week(app: Application) -> laravel::Result<()> {
    post(&app, "/waitlist", &[("email", "old@example.com")]).await;
    post(&app, "/waitlist", &[("email", "new@example.com")]).await;
    db::query!("UPDATE waitlist SET created_at = now() - interval '8 days' WHERE email = 'old@example.com'")
        .update()
        .await?;
    db::query!("UPDATE waitlist_attempts SET created_at = now() - interval '2 days'").update().await?;
    let pruned = app::waitlist::prune().await?;
    assert_eq!((pruned.unconfirmed, pruned.attempts), (1, 2));
    assert_eq!(count("old@example.com").await?, (0, 0));
    assert_eq!(count("new@example.com").await?, (1, 1));
    Ok(())
}

#[laravel::test]
async fn the_sent_page_names_the_address_once(app: Application) -> laravel::Result<()> {
    let joined = post(&app, "/waitlist", &[("email", "ada@example.com")]).await;
    joined.assert_redirect_to("/waitlist/sent");
    let sent = app.get("/waitlist/sent").with_cookies_from(&joined).await;
    sent.assert_ok().assert_see_html("confirm <strong>ada@example.com</strong>").assert_see("Wrong address?");
    // Kept for that one page only
    app.get("/waitlist/sent").with_cookies_from(&sent).await.assert_ok().assert_see("confirm your address");
    Ok(())
}

#[laravel::test]
async fn confirming_says_where_an_invited_or_signed_up_address_stands(app: Application) -> laravel::Result<()> {
    for email in ["inv@example.com", "acct@example.com", "new@example.com"] {
        post(&app, "/waitlist", &[("email", email)]).await.assert_redirect_to("/waitlist/sent");
    }
    app::auth::beta::invite("inv@example.com", None).await?;
    create!(User { pid: laravel::str::uuid7(), name: "Acct", email: "acct@example.com", staff: false }).await?;

    let invited = post(&app, "/waitlist/confirm", &[("t", &token_for("inv@example.com").await?)]).await;
    invited.assert_ok().assert_see("You're invited already").assert_dont_see("when hosted Fleetlayer opens");
    let account = post(&app, "/waitlist/confirm", &[("t", &token_for("acct@example.com").await?)]).await;
    account.assert_ok().assert_see("You have an account already").assert_see_html("href=\"/login\"");
    let new = post(&app, "/waitlist/confirm", &[("t", &token_for("new@example.com").await?)]).await;
    new.assert_ok().assert_see("You're on the waitlist").assert_see("when hosted Fleetlayer opens");
    Ok(())
}
