//! Tokens in the web app: a personal token works as its person until deleted; making one emails a notice.

use app::models::User;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;

async fn person(email: &str) -> laravel::Result<User> {
    create!(User { pid: laravel::str::uuid7(), name: "Ada", email: email, staff: false }).await
}

#[laravel::test]
async fn a_personal_token_works_until_it_is_deleted(app: Application) -> laravel::Result<()> {
    let ada = person("ada@example.com").await?;
    let made = app
        .post("/api/ui/me/tokens")
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "name": "laptop" }))
        .await;
    made.assert_ok();
    let token = made.json()["token"].as_str().unwrap().to_string();
    assert!(token.starts_with("flc_") && token.len() == 44);
    app.get("/api/v1/whoami")
        .header("authorization", format!("Bearer {token}"))
        .await
        .assert_ok()
        .assert_json_path("client.token_name", "laptop");
    let list = app.get("/api/ui/me/tokens").acting_as(&ada).await;
    list.assert_ok().assert_json_path("tokens.0.name", "laptop").assert_json_path("tokens.0.prefix", &token[..10]);
    let id = list.json()["tokens"][0]["id"].as_i64().unwrap();
    app.delete(format!("/api/ui/me/tokens/{id}"))
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_ok();
    app.get("/api/v1/whoami").header("authorization", format!("Bearer {token}")).await.assert_status(401);
    let notices: Option<i64> = db::query!("SELECT count(*) FROM emails WHERE kind = 'token_created'").scalar().await?;
    assert_eq!(notices, Some(1));
    Ok(())
}
