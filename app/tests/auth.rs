//! auth::Principal: who a request acts for, from the session or a bearer token, and what they may do.

use app::auth::{Principal, Role, Via};
use app::models::{User, token_hash};
use app::testing::fixtures;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;

async fn user(email: &str) -> laravel::Result<User> {
    create!(User { pid: laravel::str::uuid7(), name: "Ada", email: email, staff: false }).await
}

#[laravel::test]
async fn a_signed_in_user_is_the_principal(app: Application) -> laravel::Result<()> {
    let ada = user("ada@example.com").await?;
    app.get("/api/v1/whoami")
        .acting_as(&ada)
        .await
        .assert_ok()
        .assert_json_path("principal.kind", "user")
        .assert_json_path("client.source", "web");
    Ok(())
}

#[laravel::test]
async fn a_personal_token_names_its_user(app: Application) -> laravel::Result<()> {
    let ada = user("ada@example.com").await?;
    let personal = "flc_personal-test-token";
    let ph = token_hash(personal);
    let ada_id = ada.id;
    db::query!(
        "INSERT INTO user_tokens (user_id, name, token_hash, token_prefix, created_at, updated_at) \
         VALUES ({ada_id}, 'laptop', {ph}, 'flc_pe', now(), now())"
    )
    .insert()
    .await?;

    app.get("/api/v1/whoami")
        .header("authorization", format!("Bearer {personal}"))
        .await
        .assert_ok()
        .assert_json_path("principal.kind", "user")
        .assert_json_path("client.source", "token")
        .assert_json_path("client.token_name", "laptop");
    let used: Option<bool> =
        db::query!("SELECT last_used_at IS NOT NULL FROM user_tokens WHERE token_hash = {ph}").scalar().await?;
    assert_eq!(used, Some(true), "a token's use is recorded");
    app.get("/api/v1/whoami").header("authorization", "Bearer flc_nope").await.assert_status(401);
    app.get("/api/v1/whoami").header("authorization", "Bearer vci_old-prefix").await.assert_status(401);
    app.get("/api/v1/whoami").await.assert_status(401);
    Ok(())
}

#[laravel::test]
async fn roles_come_from_memberships(_app: Application) -> laravel::Result<()> {
    let ada = user("ada@example.com").await?;
    let (acme, other) = (fixtures::organization("acme").await?, fixtures::organization("other").await?);
    fixtures::member(&acme, &ada, "member").await?;
    let ada = Principal::User { user: Box::new(ada), via: Via::Session };
    assert_eq!(ada.role_in(acme.id).await?, Some(Role::Member));
    assert!(ada.can(Role::Read, acme.id).await? && ada.can(Role::Member, acme.id).await?);
    assert!(!ada.can(Role::Admin, acme.id).await?);
    assert!(!ada.can(Role::Read, other.id).await?);
    Ok(())
}
