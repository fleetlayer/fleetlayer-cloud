//! Each organization's billing owner (sc-9501): its creator to start with, they manage billing whatever their role,
//! billing emails go to them, only they hand the role on (or staff, audited), and until then they can't be removed,
//! demoted by someone else, or leave (sc-10760).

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

    // A member manages billing only as the billing owner, and only the billing owner hands it on
    billing_email(&app, &ada).await.assert_status(403);
    hand_to(&app, &eve, &ada).await.assert_status(403);
    hand_to(&app, &ada, &ada).await.assert_status(403);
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
    // Grace, an admin, can't take it back from Ada once she has it
    hand_to(&app, &grace, &ada).await.assert_ok();
    hand_to(&app, &grace, &grace).await.assert_status(403);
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
    let role = |who: &User, role: &str| {
        app.patch(format!("/api/ui/orgs/acme/members/{}", ada.pid))
            .acting_as(who)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "role": role }))
    };
    let leave = |who: &User| app.post("/api/ui/orgs/acme/leave").acting_as(who).header("sec-fetch-site", "same-origin");
    remove(&grace).await.assert_status(422);
    role(&grace, "read").await.assert_status(422);
    leave(&ada).await.assert_status(422);
    // Ada isn't an admin, so changing roles isn't hers; once she hands the billing on, Grace can
    role(&ada, "read").await.assert_status(403);
    hand_to(&app, &ada, &grace).await.assert_ok();
    role(&grace, "read").await.assert_ok();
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
        &Kind::PlanChanged { from: "No plan".into(), to: "Fleetlayer Cloud".into() },
        To::Billing(acme),
        None,
        "a",
    )
    .await?;
    assert_eq!(recipients("a").await?, vec!["grace@example.com"]);
    let ada_id = ada.id;
    db::query!("UPDATE organizations SET billing_owner_id = {ada_id} WHERE id = {acme}").update().await?;
    notify::queue(
        &Kind::PlanChanged { from: "No plan".into(), to: "Fleetlayer Cloud".into() },
        To::Billing(acme),
        None,
        "b",
    )
    .await?;
    assert_eq!(recipients("b").await?, vec!["ada@example.com"]);
    // A billing email still wins
    db::query!("UPDATE organizations SET billing_email = 'ap@example.com' WHERE id = {acme}").update().await?;
    notify::queue(
        &Kind::PlanChanged { from: "No plan".into(), to: "Fleetlayer Cloud".into() },
        To::Billing(acme),
        None,
        "c",
    )
    .await?;
    assert_eq!(recipients("c").await?, vec!["ap@example.com"]);
    Ok(())
}

#[laravel::test]
async fn a_member_leaves_but_not_the_last_admin(app: Application) -> laravel::Result<()> {
    let grace = person("Grace", "grace@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    let eve = person("Eve", "eve@example.com").await?;
    let acme = app::testing::fixtures::organization("acme").await?.id;
    join(acme, &grace, "admin").await?;
    join(acme, &ada, "member").await?;
    join(acme, &eve, "admin").await?;
    let eve_id = eve.id;
    db::query!("UPDATE organizations SET billing_owner_id = {eve_id} WHERE id = {acme}").update().await?;
    let leave = |who: &User| app.post("/api/ui/orgs/acme/leave").acting_as(who).header("sec-fetch-site", "same-origin");
    let page = app.get("/api/ui/orgs/acme").acting_as(&ada).await;
    let me = page.json()["members"].as_array().unwrap().iter().find(|m| m["you"] == true).cloned();
    assert_eq!(me.map(|m| m["name"].clone()), Some(json!("Ada")));

    leave(&ada).await.assert_ok();
    let left: Option<i64> =
        db::query!("SELECT count(*) FROM memberships WHERE organization_id = {acme}").scalar().await?;
    assert_eq!(left, Some(2));
    app.get("/api/ui/orgs/acme").acting_as(&ada).await.assert_status(404);
    // Eve hands the billing on and leaves; Grace, now the billing owner and the only admin, can't
    hand_to(&app, &eve, &grace).await.assert_ok();
    leave(&eve).await.assert_ok();
    leave(&grace).await.assert_status(422);
    Ok(())
}

#[laravel::test]
async fn staff_hand_the_billing_on_audited_and_the_old_owner_hears(app: Application) -> laravel::Result<()> {
    let grace = person("Grace", "grace@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    let sam =
        create!(User { pid: laravel::str::uuid7(), name: "Sam", email: "sam@fleetlayer.ai", staff: true }).await?;
    let acme = app::testing::fixtures::organization("acme").await?.id;
    join(acme, &grace, "admin").await?;
    join(acme, &ada, "member").await?;
    let grace_id = grace.id;
    db::query!("UPDATE organizations SET billing_owner_id = {grace_id} WHERE id = {acme}").update().await?;

    let set = |user: &str, by: &str| {
        format!("org:set-billing-owner --org acme --user {user} --by {by} --reason \"Grace left; the admins asked\"")
    };
    app.command(&set("ada@example.com", "grace@example.com"))
        .await
        .assert_failed()
        .assert_error_output_contains("isn't staff");
    app.command(&set("nobody@example.com", "sam@fleetlayer.ai")).await.assert_failed();
    app.command("org:set-billing-owner --org acme --user ada@example.com --by sam@fleetlayer.ai --reason \" \"")
        .await
        .assert_failed();
    app.command(&set("ada@example.com", "sam@fleetlayer.ai"))
        .await
        .assert_successful()
        .assert_output_contains("ada@example.com is now the billing owner of acme");
    let owner: Option<i64> =
        db::query!("SELECT billing_owner_id FROM organizations WHERE id = {acme}").scalar().await?.flatten();
    assert_eq!(owner, Some(ada.id));
    let sam_id = sam.id;
    let audit: Option<String> = db::query!(
        "SELECT arguments->>'reason' FROM admin_audit WHERE user_id = {sam_id} AND tool = 'org.set_billing_owner'"
    )
    .scalar()
    .await?;
    assert_eq!(audit.as_deref(), Some("Grace left; the admins asked"));
    let told: Option<i64> = db::query!(
        "SELECT count(*) FROM emails WHERE kind = 'billing_owner_changed' AND recipient = 'grace@example.com'"
    )
    .scalar()
    .await?;
    assert_eq!(told, Some(1));
    // Again: nothing more
    app.command(&set("ada@example.com", "sam@fleetlayer.ai"))
        .await
        .assert_successful()
        .assert_output_contains("already");
    let audits: Option<i64> = db::query!("SELECT count(*) FROM admin_audit").scalar().await?;
    assert_eq!(audits, Some(1));
    Ok(())
}

/// sc-10824: handing the billing to someone at the moment they leave never leaves it naming a non-member. Both lock
/// the organization's row, so one goes first: the leave is refused, or the hand-over is.
#[laravel::test]
async fn a_hand_over_racing_its_new_owner_leaving_never_names_a_non_member(app: Application) -> laravel::Result<()> {
    let grace = person("Grace", "grace@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    app.post("/api/ui/orgs")
        .acting_as(&grace)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "slug": "acme", "name": "Acme" }))
        .await
        .assert_ok();
    let acme: i64 = db::query!("SELECT id FROM organizations WHERE slug = 'acme'").scalar().await?.unwrap();
    let grace_id = grace.id;
    for _ in 0..10 {
        db::query!("UPDATE organizations SET billing_owner_id = {grace_id} WHERE id = {acme}").update().await?;
        let ada_id = ada.id;
        db::query!("DELETE FROM memberships WHERE organization_id = {acme} AND user_id = {ada_id}").delete().await?;
        join(acme, &ada, "member").await?;
        let leave =
            app.post("/api/ui/orgs/acme/leave").acting_as(&ada).header("sec-fetch-site", "same-origin").json(json!({}));
        let (handed, left) = tokio::join!(hand_to(&app, &grace, &ada).into_future(), leave.into_future());
        let named_a_member: Option<bool> = db::query!(
            "SELECT o.billing_owner_id IS NULL OR EXISTS (SELECT 1 FROM memberships m \
               WHERE m.organization_id = o.id AND m.user_id = o.billing_owner_id) FROM organizations o WHERE o.id = {acme}"
        )
        .scalar()
        .await?;
        assert_eq!(named_a_member, Some(true), "hand-over {}, leave {}", handed.status(), left.status());
        assert!(handed.status() == 200 || left.status() == 200, "one of them goes through");
    }
    Ok(())
}
