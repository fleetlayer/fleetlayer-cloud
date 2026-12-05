//! Each organization's billing owner (sc-9501): its creator to start with, they manage billing whatever their role,
//! billing emails go to them, admins or they hand the role on, and they can't be removed until someone else has it.

use app::models::User;
use app::notify::{self, Kind, To};
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;

async fn person(name: &str, email: &str) -> laravel::Result<User> {
    create!(User { pid: laravel::str::uuid7(), name: name, email: email, staff: false }).await
}

async fn join(org: i64, user: &User, role: &str) -> laravel::Result<()> {
    let id = user.id;
    db::query!(
        "INSERT INTO memberships (organization_id, user_id, role, source, created_at, updated_at) \
         VALUES ({org}, {id}, {role}, 'invite', now(), now())"
    )
    .insert()
    .await?;
    Ok(())
}

fn billing_email(app: &Application, who: &User) -> laravel::testing::TestRequest {
    app.put("/api/ui/orgs/acme/billing-email")
        .acting_as(who)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "billing_email": "ap@example.com" }))
}

fn hand_to(app: &Application, who: &User, to: &User) -> laravel::testing::TestRequest {
    app.put("/api/ui/orgs/acme/billing-owner")
        .acting_as(who)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "member": to.pid.to_string() }))
}

#[laravel::test]
async fn the_creator_owns_the_bill_and_can_hand_it_on(app: Application) -> laravel::Result<()> {
    let grace = person("Grace", "grace@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    let eve = person("Eve", "eve@example.com").await?;
    app.post("/api/ui/orgs")
        .acting_as(&grace)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "slug": "acme", "name": "Acme" }))
        .await
        .assert_ok();
    let acme: i64 = db::query!("SELECT id FROM organizations WHERE slug = 'acme'").scalar().await?.unwrap();
    join(acme, &ada, "member").await?;
    join(acme, &eve, "read").await?;
    let page = app.get("/api/ui/orgs/acme").acting_as(&grace).await;
    page.assert_ok().assert_json_path("can_manage_billing", true).assert_json_path("members.0.billing_owner", true);

    // A member manages billing only as the billing owner
    billing_email(&app, &ada).await.assert_status(403);
    hand_to(&app, &eve, &ada).await.assert_status(403);
    hand_to(&app, &grace, &ada).await.assert_ok();
    let owner: Option<i64> =
        db::query!("SELECT billing_owner_id FROM organizations WHERE id = {acme}").scalar().await?.flatten();
    assert_eq!(owner, Some(ada.id));
    app.get("/api/ui/orgs/acme").acting_as(&ada).await.assert_json_path("can_manage_billing", true);
    billing_email(&app, &ada).await.assert_ok();
    // The billing owner hands it on too, but only to a member
    let stranger = person("Sam", "sam@example.com").await?;
    hand_to(&app, &ada, &stranger).await.assert_status(422);
    hand_to(&app, &ada, &grace).await.assert_ok();
    billing_email(&app, &ada).await.assert_status(403);
    Ok(())
}

#[laravel::test]
async fn the_billing_owner_stays_until_someone_else_is(app: Application) -> laravel::Result<()> {
    let grace = person("Grace", "grace@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    let acme = app::testing::fixtures::organization("acme").await?.id;
    join(acme, &grace, "admin").await?;
    join(acme, &ada, "member").await?;
    let ada_id = ada.id;
    db::query!("UPDATE organizations SET billing_owner_id = {ada_id} WHERE id = {acme}").update().await?;

    let remove = |who: &User| {
        app.delete(format!("/api/ui/orgs/acme/members/{}", ada.pid))
            .acting_as(who)
            .header("sec-fetch-site", "same-origin")
    };
    remove(&grace).await.assert_status(422);
    hand_to(&app, &grace, &grace).await.assert_ok();
    remove(&grace).await.assert_ok();
    Ok(())
}

#[laravel::test]
async fn billing_emails_go_to_the_billing_owner(app: Application) -> laravel::Result<()> {
    let _ = app;
    let grace = person("Grace", "grace@example.com").await?;
    let alan = person("Alan", "alan@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    let acme = app::testing::fixtures::organization("acme").await?.id;
    join(acme, &grace, "admin").await?;
    join(acme, &alan, "admin").await?;
    join(acme, &ada, "member").await?;
    let recipients = async |key: &str| -> laravel::Result<Vec<String>> {
        let key = format!("{key}%");
        db::query!("SELECT recipient FROM emails WHERE dedupe_key LIKE {key} ORDER BY recipient")
            .select_as::<String>()
            .await
    };

    // Nobody named: the first admin
    notify::queue(
        &Kind::OutOfCredits { plan: "Team".into(), renews: "1 January".into(), packs: false },
        To::Billing(acme),
        None,
        "a",
    )
    .await?;
    assert_eq!(recipients("a").await?, vec!["grace@example.com"]);
    let ada_id = ada.id;
    db::query!("UPDATE organizations SET billing_owner_id = {ada_id} WHERE id = {acme}").update().await?;
    notify::queue(
        &Kind::OutOfCredits { plan: "Team".into(), renews: "1 January".into(), packs: false },
        To::Billing(acme),
        None,
        "b",
    )
    .await?;
    assert_eq!(recipients("b").await?, vec!["ada@example.com"]);
    // A billing email still wins
    db::query!("UPDATE organizations SET billing_email = 'ap@example.com' WHERE id = {acme}").update().await?;
    notify::queue(
        &Kind::OutOfCredits { plan: "Team".into(), renews: "1 January".into(), packs: false },
        To::Billing(acme),
        None,
        "c",
    )
    .await?;
    assert_eq!(recipients("c").await?, vec!["ap@example.com"]);
    Ok(())
}
