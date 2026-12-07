//! A person deletes their own account (`app::auth::account_delete`): refused while they're an organization's billing
//! owner or only admin with others in it; otherwise they leave, organizations only they belong to go with it, the row
//! is emptied at once and purged 30 days later.

use app::models::{Organization, User};
use app::testing::fixtures;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;

async fn person(name: &str, email: &str) -> laravel::Result<User> {
    create!(User { pid: laravel::str::uuid7(), name: name, email: email, staff: false }).await
}

fn delete(app: &Application, who: &User, confirm: &str) -> laravel::testing::TestRequest {
    app.delete("/api/ui/me")
        .acting_as(who)
        .with_session(fixtures::signed_in(0))
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "confirm": confirm }))
}

async fn org_exists(slug: &str) -> laravel::Result<bool> {
    Ok(db::query!("SELECT EXISTS (SELECT 1 FROM organizations WHERE slug = {slug})")
        .scalar::<bool>()
        .await?
        .unwrap_or(false))
}

#[laravel::test]
async fn a_person_deletes_their_account_and_its_own_organizations_go_with_it(app: Application) -> laravel::Result<()> {
    let ada = person("Ada", "ada@example.com").await?;
    let grace = person("Grace", "grace@example.com").await?;
    Organization::create_personal(&ada).await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &grace, "admin").await?;
    fixtures::member(&acme, &ada, "member").await?;
    let (id, pid) = (ada.id, ada.pid);
    db::query!(
        "INSERT INTO identities (user_id, forge, forge_user_id, login, created_at, updated_at) \
         VALUES ({id}, 'github', '42', 'ada', now(), now())"
    )
    .insert()
    .await?;

    let me = app.get("/api/ui/me").acting_as(&ada).await;
    assert_eq!(me.json()["delete_blocked"], json!([]), "{}", me.json());
    delete(&app, &ada, "someone@example.com").await.assert_status(422);
    delete(&app, &ada, "ADA@example.com").await.assert_ok();

    let row = db::query!(
        "SELECT name, email, pid = {pid} AS same_pid, purge_at > now() + interval '29 days' AS later, \
           (SELECT count(*) FROM memberships WHERE user_id = users.id) + \
           (SELECT count(*) FROM identities WHERE user_id = users.id) AS left \
         FROM users WHERE id = {id}"
    )
    .select_one()
    .await?
    .expect("the row stays until the purge");
    assert_eq!(row.try_get::<String>("name")?, "Deleted account");
    assert!(!row.try_get::<String>("email")?.contains("ada"), "the address is gone");
    assert!(!row.try_get::<bool>("same_pid")?, "no session or token finds it");
    assert!(row.try_get::<bool>("later")?);
    assert_eq!(row.try_get::<i64>("left")?, 0);
    assert!(org_exists("acme").await?, "an organization with others in it stays");
    let personal: Option<i64> = db::query!("SELECT count(*) FROM organizations WHERE slug <> 'acme'").scalar().await?;
    assert_eq!(personal, Some(0), "their own organization went with it");
    let told: Vec<String> =
        db::query!("SELECT recipient FROM emails WHERE kind = 'account_deleted'").select_as().await?;
    assert_eq!(told, vec!["ada@example.com"]);
    let found = laravel::auth::UserProvider::find(&app::models::Users, &pid).await?;
    assert!(found.is_none(), "a session or token holding the old pid finds nobody");

    db::query!("UPDATE users SET purge_at = now() - interval '1 minute' WHERE id = {id}").update().await?;
    assert_eq!(app::retention::prune().await?.accounts, 1);
    let audit: Option<i64> =
        db::query!("SELECT count(*) FROM admin_audit WHERE tool = 'account.delete' AND user_id IS NULL")
            .scalar()
            .await?;
    assert_eq!(audit, Some(1), "the deletion's record outlives the row");
    Ok(())
}

#[laravel::test]
async fn the_billing_owner_or_only_admin_hands_on_first(app: Application) -> laravel::Result<()> {
    let grace = person("Grace", "grace@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &grace, "admin").await?;
    fixtures::member(&acme, &ada, "member").await?;

    let me = app.get("/api/ui/me").acting_as(&grace).await;
    let why = me.json()["delete_blocked"][0].as_str().unwrap_or_default().to_string();
    assert!(why.contains("billing owner of"), "{why}");
    delete(&app, &grace, "grace@example.com").await.assert_status(422).assert_see("hand the billing on");

    // Billing handed to Ada: Grace is still the only admin
    let (org, ada_id) = (acme.id, ada.id);
    db::query!("UPDATE organizations SET billing_owner_id = {ada_id} WHERE id = {org}").update().await?;
    delete(&app, &grace, "grace@example.com").await.assert_status(422).assert_see("only admin");
    db::query!("UPDATE memberships SET role = 'admin' WHERE user_id = {ada_id}").update().await?;
    delete(&app, &grace, "grace@example.com").await.assert_ok();
    assert!(org_exists("acme").await?);

    // A subscription keeps an organization only they belong to, and so the account
    db::query!(
        "UPDATE organizations SET stripe_subscription_id = 'sub_1', subscription_status = 'active' WHERE id = {org}"
    )
    .update()
    .await?;
    db::query!("DELETE FROM memberships WHERE organization_id = {org} AND user_id <> {ada_id}").delete().await?;
    delete(&app, &ada, "ada@example.com").await.assert_status(422).assert_see("would be deleted with it");
    assert!(org_exists("acme").await?);
    Ok(())
}

#[laravel::test]
async fn a_cli_sign_in_approved_before_the_delete_gets_no_token(app: Application) -> laravel::Result<()> {
    let ada = person("Ada", "ada@example.com").await?;
    let pair = app.post("/api/v1/device/code").json(json!({ "name": "fleetlayer CLI on ada-laptop" })).await;
    let device = pair.json()["device_code"].as_str().unwrap_or_default().to_string();
    let user_code = pair.json()["user_code"].as_str().unwrap_or_default().to_string();
    app.post(format!("/api/ui/device/{user_code}"))
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "approve": true }))
        .await
        .assert_ok();
    // A token made before the delete stops working too
    let id = ada.id;
    db::query!(
        "INSERT INTO user_tokens (user_id, name, token_hash, token_prefix, created_at, updated_at) \
         VALUES ({id}, 'old', 'h', 'flc_x', now(), now())"
    )
    .insert()
    .await?;
    delete(&app, &ada, "ada@example.com").await.assert_ok();

    let poll = app.post("/api/v1/device/token").json(json!({ "device_code": device })).await;
    assert!(poll.json()["token"].is_null(), "{}", poll.json());
    let tokens: Option<i64> = db::query!("SELECT count(*) FROM user_tokens").scalar().await?;
    assert_eq!(tokens, Some(0));
    // Defence in depth: a row that still names the account finds nobody
    let hash = app::models::token_hash("flc_late");
    db::query!(
        "INSERT INTO user_tokens (user_id, name, token_hash, token_prefix, created_at, updated_at) \
         VALUES ({id}, 'late', {hash}, 'flc_y', now(), now())"
    )
    .insert()
    .await?;
    assert!(app::auth::Principal::from_token("flc_late").await?.is_none());
    Ok(())
}

/// sc-10849: a delete needs a sign-in from the last 10 minutes, so an open or taken session can't do it alone.
#[laravel::test]
async fn deleting_needs_a_recent_sign_in(app: Application) -> laravel::Result<()> {
    let ada = person("Ada", "ada@example.com").await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &ada, "admin").await?;
    let request = |path: &str, confirm: &str, session: Option<serde_json::Value>| {
        let r = app.delete(path).acting_as(&ada).header("sec-fetch-site", "same-origin");
        let r = match session {
            Some(s) => r.with_session(s),
            None => r,
        };
        r.json(json!({ "confirm": confirm }))
    };
    for session in [None, Some(fixtures::signed_in(11))] {
        request("/api/ui/orgs/acme", "acme", session.clone()).await.assert_status(428).assert_see("sign in again");
        request("/api/ui/me", "ada@example.com", session).await.assert_status(428);
    }
    assert!(org_exists("acme").await?);
    request("/api/ui/orgs/acme", "acme", Some(fixtures::signed_in(9))).await.assert_ok();
    Ok(())
}
