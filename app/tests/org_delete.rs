//! An admin deletes an organization (`app::auth::org_delete`): only when no hosted plane was sent to the provisioner,
//! no subscription is live, and it isn't someone's own; the other members are told.

use app::models::User;
use app::testing::fixtures;
use laravel::db;
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;

async fn person(name: &str, email: &str) -> laravel::Result<User> {
    create!(User { pid: laravel::str::uuid7(), name: name, email: email, staff: false }).await
}

/// Acme, with Grace an admin and Ada a member, and a pending invitation.
async fn acme() -> laravel::Result<(i64, User, User)> {
    let grace = person("Grace", "grace@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &grace, "admin").await?;
    fixtures::member(&acme, &ada, "member").await?;
    let id = acme.id;
    db::query!(
        "INSERT INTO invitations (pid, organization_id, email, role, created_at, updated_at, expires_at) \
         VALUES (gen_random_uuid(), {id}, 'eve@example.com', 'member', now(), now(), now() + interval '7 days')"
    )
    .insert()
    .await?;
    Ok((id, grace, ada))
}

fn delete(app: &Application, who: &User, confirm: &str) -> laravel::testing::TestRequest {
    app.delete("/api/ui/orgs/acme")
        .acting_as(who)
        .with_session(fixtures::signed_in(0))
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "confirm": confirm }))
}

async fn exists(id: i64) -> laravel::Result<bool> {
    Ok(db::query!("SELECT EXISTS (SELECT 1 FROM organizations WHERE id = {id})")
        .scalar::<bool>()
        .await?
        .unwrap_or(false))
}

#[laravel::test]
async fn an_admin_deletes_an_organization_and_its_members_hear(app: Application) -> laravel::Result<()> {
    let (id, grace, ada) = acme().await?;
    // A plane never sent to the provisioner goes with it
    db::query!(
        "INSERT INTO planes (pid, organization_id, name, region) VALUES (gen_random_uuid(), {id}, 'acme', 'eu')"
    )
    .insert()
    .await?;
    let page = app.get("/api/ui/orgs/acme").acting_as(&grace).await;
    assert_eq!(page.json()["delete_blocked"], serde_json::Value::Null, "{}", page.json());

    delete(&app, &ada, "acme").await.assert_status(403);
    delete(&app, &grace, "acme-typo").await.assert_status(422);
    assert!(exists(id).await?);
    delete(&app, &grace, "acme").await.assert_ok();
    assert!(!exists(id).await?);
    let left: Option<i64> = db::query!(
        "SELECT (SELECT count(*) FROM planes) + (SELECT count(*) FROM invitations) + (SELECT count(*) FROM memberships)"
    )
    .scalar()
    .await?;
    assert_eq!(left, Some(0));
    let audit: Option<String> =
        db::query!("SELECT arguments->>'organization' FROM admin_audit WHERE tool = 'orgs.delete'").scalar().await?;
    assert_eq!(audit.as_deref(), Some("acme"), "support can see who deleted what");
    let told: Vec<String> =
        db::query!("SELECT recipient FROM emails WHERE kind = 'org_deleted' ORDER BY recipient").select_as().await?;
    assert_eq!(told, vec!["ada@example.com"], "the others, not the admin who did it");
    Ok(())
}

#[laravel::test]
async fn an_organization_that_reaches_outside_the_app_stays(app: Application) -> laravel::Result<()> {
    let (id, grace, _) = acme().await?;
    let refused = async |why: &str| -> laravel::Result<()> {
        let res = delete(&app, &grace, "acme").await;
        let res = res.assert_status(422);
        assert!(res.text().contains(why), "{}", res.text());
        let page = app.get("/api/ui/orgs/acme").acting_as(&grace).await;
        assert!(page.json()["delete_blocked"].as_str().is_some_and(|b| b.contains(why)), "{}", page.json());
        assert!(exists(id).await?);
        Ok(())
    };

    // A plane sent to the provisioner, even one deleted since: the provisioner holds its name and data
    db::query!(
        "INSERT INTO planes (pid, organization_id, name, region, sent_at, deleted_at) \
         VALUES (gen_random_uuid(), {id}, 'acme', 'eu', now(), now())"
    )
    .insert()
    .await?;
    refused("it has had a hosted plane").await?;
    db::query!("DELETE FROM planes").delete().await?;

    // Someone's own organization goes with their account
    let grace_id = grace.id;
    db::query!("UPDATE users SET personal_organization_id = {id} WHERE id = {grace_id}").update().await?;
    refused("someone's own organization").await?;
    db::query!("UPDATE users SET personal_organization_id = NULL").update().await?;

    delete(&app, &grace, "acme").await.assert_ok();
    Ok(())
}

fn with_stripe() -> Application {
    app::testing::configure().with_env("FLEETLAYER_STRIPE_SECRET_KEY", "sk_test_x").create()
}

/// sc-10828: an open Checkout is expired first, so nothing paid for before the delete finishes after it; a Stripe that
/// can't be asked keeps the organization.
#[laravel::test(app = with_stripe)]
async fn open_checkouts_are_expired_first_and_stripe_down_keeps_it(app: Application) -> laravel::Result<()> {
    let (id, grace, _) = acme().await?;
    db::query!("UPDATE organizations SET stripe_customer_id = 'cus_1' WHERE id = {id}").update().await?;
    let stripe = client::fake().with(
        "api.stripe.com/v1/checkout/sessions*",
        client::sequence()
            .push(client::response().status(500).json(json!({ "error": { "message": "down" } })))
            .push(json!({ "data": [ { "id": "cs_1" } ] }))
            .push(json!({ "id": "cs_1", "status": "expired" })),
    );
    delete(&app, &grace, "acme").await.assert_status(503);
    assert!(exists(id).await?);
    delete(&app, &grace, "acme").await.assert_ok();
    stripe.assert_sent(|r| {
        r.method().as_str() == "GET" && r.url().contains("customer=cus_1") && r.url().contains("status=open")
    });
    stripe.assert_sent(|r| r.method().as_str() == "POST" && r.url().ends_with("/v1/checkout/sessions/cs_1/expire"));
    assert!(!exists(id).await?);
    Ok(())
}

/// Option (a): a live subscription ends at once with no refund (a comment marks it, so its late events refund nothing),
/// and whoever gets the billing emails has a receipt; a Stripe that refuses keeps the organization and its plan.
#[laravel::test(app = with_stripe)]
async fn a_live_subscription_ends_with_its_organization(app: Application) -> laravel::Result<()> {
    let (id, grace, ada) = acme().await?;
    db::query!(
        "UPDATE organizations SET stripe_subscription_id = 'sub_1', subscription_status = 'active', plan = 'cloud' \
         WHERE id = {id}"
    )
    .update()
    .await?;
    let page = app.get("/api/ui/orgs/acme").acting_as(&grace).await;
    assert_eq!(page.json()["delete_blocked"], serde_json::Value::Null, "{}", page.json());
    // Another admin can't end the billing owner's subscription
    db::query!("UPDATE memberships SET role = 'admin' WHERE organization_id = {id}").update().await?;
    let other = app.get("/api/ui/orgs/acme").acting_as(&ada).await;
    let why = other.json()["delete_blocked"].as_str().unwrap_or_default().to_string();
    assert!(why.contains("only its billing owner (Grace)"), "{why}");
    delete(&app, &ada, "acme").await.assert_status(422);
    let stripe = client::fake().with(
        "api.stripe.com/v1/subscriptions/sub_1*",
        client::sequence()
            .push(client::response().status(500).json(json!({ "error": { "message": "down" } })))
            .push(json!({ "id": "sub_1", "status": "canceled" })),
    );
    delete(&app, &grace, "acme").await.assert_status(503);
    assert!(exists(id).await?, "Stripe down: nothing is deleted");
    delete(&app, &grace, "acme").await.assert_ok();
    assert!(!exists(id).await?);
    stripe.assert_sent(|r| {
        r.method().as_str() == "DELETE"
            && r.url().contains("/v1/subscriptions/sub_1?")
            && r.url().contains("prorate=false")
            && r.url().contains("cancellation_details%5Bcomment%5D=Fleetlayer")
    });
    let receipt: Vec<String> =
        db::query!("SELECT recipient FROM emails WHERE kind = 'subscription_ended_with_org'").select_as().await?;
    assert_eq!(receipt, vec!["grace@example.com"], "the billing owner: its first admin");
    Ok(())
}
