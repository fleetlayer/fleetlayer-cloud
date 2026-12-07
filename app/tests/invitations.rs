//! Invitations wait for their invitee to accept; only admins invite and manage members; an organization keeps an
//! admin; invitation emails are limited per day.

use app::models::User;
use laravel::db;
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;

async fn person(name: &str, email: &str) -> laravel::Result<User> {
    let user = create!(User { pid: laravel::str::uuid7(), name: name, email: email, staff: false }).await?;
    let id = user.id;
    db::query!("UPDATE users SET email_verified_at = now() WHERE id = {id}").update().await?;
    User::find_or_fail(id).await
}

async fn org(slug: &str) -> laravel::Result<i64> {
    Ok(db::query!(
        "INSERT INTO organizations (pid, slug, name, created_at, updated_at) \
         VALUES (gen_random_uuid(), {slug}, 'Acme', now(), now()) RETURNING id"
    )
    .scalar()
    .await?
    .unwrap())
}

async fn join(org: i64, user: &User, role: &str, source: &str) -> laravel::Result<()> {
    let id = user.id;
    db::query!(
        "INSERT INTO memberships (organization_id, user_id, role, source, created_at, updated_at) \
         VALUES ({org}, {id}, {role}, {source}, now(), now())"
    )
    .insert()
    .await?;
    Ok(())
}

async fn role_of(org: i64, user: &User) -> laravel::Result<Option<String>> {
    let id = user.id;
    db::query!("SELECT role FROM memberships WHERE organization_id = {org} AND user_id = {id}").scalar().await
}

#[laravel::test]
async fn an_invitation_waits_for_its_invitee_to_accept(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let admin = person("Grace", "grace@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    join(acme, &admin, "admin", "created").await?;

    let sent = app
        .post("/api/ui/orgs/acme/invitations")
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "invitee": "Ada@Example.com", "role": "member" }))
        .await;
    sent.assert_ok().assert_json_path("invitee", "ada@example.com").assert_json_path("role", "member");
    let id = sent.json()["id"].as_str().unwrap().to_string();
    assert_eq!(role_of(acme, &ada).await?, None, "nobody joins without saying so");
    let emails: Option<i64> =
        db::query!("SELECT count(*) FROM emails WHERE kind = 'invited' AND recipient = 'ada@example.com'")
            .scalar()
            .await?;
    assert_eq!(emails, Some(1));

    app.get("/api/ui/orgs/acme/members")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_json_path("invitations.0.id", id.as_str());
    app.get("/api/ui/invitations")
        .acting_as(&ada)
        .await
        .assert_ok()
        .assert_json_path("invitations.0.organization.slug", "acme")
        .assert_json_path("invitations.0.invited_by", "Grace");

    // Someone else can't take it.
    let eve = person("Eve", "eve@example.com").await?;
    app.post(format!("/api/ui/invitations/{id}/accept"))
        .acting_as(&eve)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_status(404);

    app.post(format!("/api/ui/invitations/{id}/accept"))
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_ok()
        .assert_json_path("slug", "acme");
    assert_eq!(role_of(acme, &ada).await?.as_deref(), Some("member"));
    let added: Option<i64> =
        db::query!("SELECT count(*) FROM emails WHERE kind = 'added_to_org' AND recipient = 'ada@example.com'")
            .scalar()
            .await?;
    assert_eq!(added, Some(1), "she's told she joined");
    // A second click finds nothing to accept.
    app.post(format!("/api/ui/invitations/{id}/accept"))
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_status(404);
    app.get("/api/ui/invitations").acting_as(&ada).await.assert_json_path("invitations", json!([]));
    let members = app.get("/api/ui/orgs/acme/members").acting_as(&ada).await;
    members.assert_ok().assert_json_path("members.0.name", "Grace").assert_json_path("members.1.name", "Ada");
    assert!(members.json()["members"][0]["email"].is_null(), "a member doesn't see emails");
    Ok(())
}

#[laravel::test]
async fn only_admins_invite_and_an_invitation_never_lowers_a_role(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let admin = person("Grace", "grace@example.com").await?;
    let member = person("Ada", "ada@example.com").await?;
    let outsider = person("Eve", "eve@example.com").await?;
    join(acme, &admin, "admin", "created").await?;
    join(acme, &member, "member", "invite").await?;
    for (who, status) in [(&member, 403), (&outsider, 404)] {
        app.post("/api/ui/orgs/acme/invitations")
            .acting_as(who)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "invitee": "someone@example.com", "role": "admin" }))
            .await
            .assert_status(status);
    }

    // By GitHub login, for someone who has signed in with it: it's recorded for their account.
    let ada_id = member.id;
    db::query!(
        "INSERT INTO identities (user_id, forge, site, forge_user_id, login, created_at, updated_at) \
         VALUES ({ada_id}, 'github', '', '1', 'ada-l', now(), now())"
    )
    .insert()
    .await?;
    // She's a member already: inviting her as read-only (or member) changes nothing, so it's refused (sc-10757)
    for role in ["read", "member"] {
        app.post("/api/ui/orgs/acme/invitations")
            .acting_as(&admin)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "invitee": "@Ada-L", "role": role }))
            .await
            .assert_status(422);
    }
    let sent = app
        .post("/api/ui/orgs/acme/invitations")
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "invitee": "@Ada-L", "role": "admin" }))
        .await;
    sent.assert_ok().assert_json_path("invitee", "@Ada-L (GitHub)");
    // An invitation from before she held her role (made here directly) never lowers it when accepted
    let (admin_id, member_id) = (admin.id, member.id);
    let id: String = db::query!(
        "UPDATE invitations SET role = 'read', invited_by = {admin_id}, for_user_id = {member_id} \
         WHERE organization_id = {acme} RETURNING pid::text"
    )
    .scalar()
    .await?
    .expect("the invitation");
    app.post(format!("/api/ui/invitations/{id}/accept"))
        .acting_as(&member)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_ok();
    assert_eq!(role_of(acme, &member).await?.as_deref(), Some("member"));

    // Declining withdraws it.
    let again = app
        .post("/api/ui/orgs/acme/invitations")
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "invitee": "eve@example.com", "role": "member" }))
        .await;
    let id = again.json()["id"].as_str().unwrap().to_string();
    app.post(format!("/api/ui/invitations/{id}/decline"))
        .acting_as(&outsider)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_ok();
    app.get("/api/ui/orgs/acme/members").acting_as(&admin).await.assert_json_path("invitations", json!([]));
    Ok(())
}

#[laravel::test]
async fn admins_manage_members_and_the_organization_keeps_an_admin(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let admin = person("Grace", "grace@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    join(acme, &admin, "admin", "created").await?;
    join(acme, &ada, "member", "invite").await?;

    app.patch(format!("/api/ui/orgs/acme/members/{}", admin.pid))
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "role": "member" }))
        .await
        .assert_status(422);
    app.patch(format!("/api/ui/orgs/acme/members/{}", ada.pid))
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "role": "admin" }))
        .await
        .assert_status(403);
    app.patch(format!("/api/ui/orgs/acme/members/{}", ada.pid))
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "role": "admin" }))
        .await
        .assert_ok();
    assert_eq!(role_of(acme, &ada).await?.as_deref(), Some("admin"));

    // With another admin now, Grace can leave; then Ada is the last admin and can't.
    app.delete(format!("/api/ui/orgs/acme/members/{}", admin.pid))
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_ok();
    assert_eq!(role_of(acme, &admin).await?, None);
    app.delete(format!("/api/ui/orgs/acme/members/{}", ada.pid))
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_status(422);
    let told: Option<i64> =
        db::query!("SELECT count(*) FROM emails WHERE recipient = 'grace@example.com'").scalar().await?;
    assert_eq!(told, Some(0), "someone removing themselves isn't emailed");
    Ok(())
}

#[laravel::test]
async fn invitation_emails_are_limited_per_recipient(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let admin = person("Grace", "grace@example.com").await?;
    join(acme, &admin, "admin", "created").await?;
    for n in 0..3 {
        let key = format!("old:{n}");
        db::query!(
            "INSERT INTO emails (kind, dedupe_key, recipient, data) VALUES ('invited', {key}, 'ada@example.com', '[]')"
        )
        .insert()
        .await?;
    }
    app.post("/api/ui/orgs/acme/invitations")
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "invitee": "ada@example.com", "role": "member" }))
        .await
        .assert_status(429);
    app.post("/api/ui/orgs/acme/invitations")
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "invitee": "not an address", "role": "member" }))
        .await
        .assert_status(422);
    Ok(())
}

#[laravel::test]
async fn staff_are_no_admins_of_organizations_they_are_not_in(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let admin = person("Grace", "grace@example.com").await?;
    join(acme, &admin, "admin", "created").await?;
    let staff = person("Sam", "sam@example.com").await?;
    let staff_id = staff.id;
    db::query!("UPDATE users SET staff = true WHERE id = {staff_id}").update().await?;
    let staff = User::find_or_fail(staff_id).await?;
    app.get("/api/ui/orgs/acme/members").acting_as(&staff).await.assert_status(404);
    app.post("/api/ui/orgs/acme/invitations")
        .acting_as(&staff)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "invitee": "eve@example.com", "role": "admin" }))
        .await
        .assert_status(404);
    Ok(())
}

async fn expire(email: &str, ago: &str) -> laravel::Result<()> {
    db::query!("UPDATE invitations SET expires_at = now() - {ago}::interval WHERE email = {email}").update().await?;
    Ok(())
}

async fn invited_emails(to: &str) -> laravel::Result<i64> {
    Ok(db::query!("SELECT count(*) FROM emails WHERE kind = 'invited' AND recipient = {to}")
        .scalar()
        .await?
        .unwrap_or(0))
}

#[laravel::test]
async fn an_invitation_expires_after_a_week_and_admins_send_it_again(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let admin = person("Grace", "grace@example.com").await?;
    let member = person("Linus", "linus@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    join(acme, &admin, "admin", "created").await?;
    join(acme, &member, "member", "invite").await?;
    let sent = app
        .post("/api/ui/orgs/acme/invitations")
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "invitee": "ada@example.com", "role": "member" }))
        .await;
    sent.assert_ok().assert_json_path("expired", false);
    let id = sent.json()["id"].as_str().unwrap().to_string();
    let days: Option<f64> = db::query!(
        "SELECT extract(epoch FROM expires_at - now())::float8 / 86400 FROM invitations WHERE email = 'ada@example.com'"
    )
    .scalar()
    .await?;
    assert!((6.9..=7.0).contains(&days.unwrap()), "it lasts 7 days: {days:?}");
    // Changing its role sends no second email.
    app.post("/api/ui/orgs/acme/invitations")
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "invitee": "ada@example.com", "role": "read" }))
        .await
        .assert_ok();
    assert_eq!(invited_emails("ada@example.com").await?, 1);

    expire("ada@example.com", "1 minute").await?;
    app.get("/api/ui/invitations").acting_as(&ada).await.assert_json_path("invitations", json!([]));
    app.post(format!("/api/ui/invitations/{id}/accept"))
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_status(404);
    app.get("/api/ui/orgs/acme/members")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_json_path("invitations.0.expired", true);

    // Only its admins send it again.
    app.post(format!("/api/ui/orgs/acme/invitations/{id}/resend"))
        .acting_as(&member)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_status(403);
    app.post(format!("/api/ui/orgs/acme/invitations/{id}/resend"))
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_ok()
        .assert_json_path("expired", false)
        .assert_json_path("role", "read");
    assert_eq!(invited_emails("ada@example.com").await?, 2, "sending again is a new email");
    app.post(format!("/api/ui/invitations/{id}/accept"))
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_ok();
    assert_eq!(role_of(acme, &ada).await?.as_deref(), Some("read"));
    // Single-use: once accepted, there's nothing to send again.
    app.post(format!("/api/ui/orgs/acme/invitations/{id}/resend"))
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_status(404);
    Ok(())
}

#[laravel::test]
async fn inviting_someone_whose_invitation_expired_sends_it_again(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let admin = person("Grace", "grace@example.com").await?;
    join(acme, &admin, "admin", "created").await?;
    for _ in 0..2 {
        app.post("/api/ui/orgs/acme/invitations")
            .acting_as(&admin)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "invitee": "ada@example.com", "role": "member" }))
            .await
            .assert_ok()
            .assert_json_path("expired", false);
        expire("ada@example.com", "1 minute").await?;
    }
    assert_eq!(invited_emails("ada@example.com").await?, 2);
    let rows: Option<i64> =
        db::query!("SELECT count(*) FROM invitations WHERE email = 'ada@example.com'").scalar().await?;
    assert_eq!(rows, Some(1), "the same invitation, sent again");
    Ok(())
}

#[laravel::test]
async fn staff_see_open_invitations_and_revoke_them(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let admin = person("Grace", "grace@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    join(acme, &admin, "admin", "created").await?;
    let staff =
        create!(User { pid: laravel::str::uuid7(), name: "Staff", email: "staff@fleetlayer.ai", staff: true }).await?;
    for invitee in ["ada@example.com", "old@example.com"] {
        app.post("/api/ui/orgs/acme/invitations")
            .acting_as(&admin)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "invitee": invitee, "role": "member" }))
            .await
            .assert_ok();
    }
    expire("old@example.com", "1 minute").await?;

    app.get("/api/ui/staff/invitations").acting_as(&admin).await.assert_status(404);
    let list = app.get("/api/ui/staff/invitations").acting_as(&staff).await;
    list.assert_ok()
        .assert_json_path("invitations.0.invitee", "ada@example.com")
        .assert_json_path("invitations.0.organization.slug", "acme")
        .assert_json_path("invitations.0.invited_by", "Grace");
    assert_eq!(list.json()["invitations"].as_array().unwrap().len(), 1, "expired ones aren't open");
    let id = list.json()["invitations"][0]["id"].as_str().unwrap().to_string();

    app.delete(format!("/api/ui/staff/invitations/{id}"))
        .acting_as(&admin)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_status(404);
    app.delete(format!("/api/ui/staff/invitations/{id}"))
        .acting_as(&staff)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_ok();
    app.get("/api/ui/invitations").acting_as(&ada).await.assert_json_path("invitations", json!([]));
    app.get("/api/ui/staff/invitations").acting_as(&staff).await.assert_json_path("invitations", json!([]));
    Ok(())
}

#[laravel::test]
async fn expired_invitations_go_a_week_later_with_their_emails(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let admin = person("Grace", "grace@example.com").await?;
    join(acme, &admin, "admin", "created").await?;
    for invitee in ["ada@example.com", "recent@example.com"] {
        app.post("/api/ui/orgs/acme/invitations")
            .acting_as(&admin)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "invitee": invitee, "role": "member" }))
            .await
            .assert_ok();
    }
    expire("ada@example.com", "8 days").await?;
    expire("recent@example.com", "6 days").await?;
    let pruned = app::waitlist::prune().await?;
    assert_eq!(pruned.org_invitations, 1);
    let left: Vec<String> = db::query!("SELECT email FROM invitations ORDER BY id").select_as::<String>().await?;
    assert_eq!(left, vec!["recent@example.com".to_string()]);
    assert_eq!(invited_emails("ada@example.com").await?, 0, "its email went too");
    assert_eq!(invited_emails("recent@example.com").await?, 1);
    Ok(())
}

async fn invite(app: &Application, by: &User, invitee: &str, role: &str) -> String {
    let sent = app
        .post("/api/ui/orgs/acme/invitations")
        .acting_as(by)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "invitee": invitee, "role": role }))
        .await;
    sent.assert_ok();
    sent.json()["id"].as_str().expect("an invitation id").to_string()
}

async fn accept(app: &Application, user: &User, id: &str) -> TestResponse {
    app.post(format!("/api/ui/invitations/{id}/accept")).acting_as(user).header("sec-fetch-site", "same-origin").await
}

/// sc-10758: an admin who's removed or demoted can't come back through an invitation they sent while they were one.
#[laravel::test]
async fn an_invitation_counts_only_while_its_sender_is_an_admin(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let grace = person("Grace", "grace@example.com").await?;
    let mallory = person("Mallory", "mallory@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    join(acme, &grace, "admin", "created").await?;
    join(acme, &mallory, "admin", "invite").await?;
    // While an admin, Mallory invites a second address of theirs, and a friend
    let alt = person("Mallory again", "mallory.alt@example.com").await?;
    let back_door = invite(&app, &mallory, "mallory.alt@example.com", "admin").await;
    let friend = invite(&app, &mallory, "ada@example.com", "member").await;

    app.delete(format!("/api/ui/orgs/acme/members/{}", mallory.pid))
        .acting_as(&grace)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_ok();
    let left: Option<i64> =
        db::query!("SELECT count(*) FROM invitations WHERE organization_id = {acme}").scalar().await?;
    assert_eq!(left, Some(0), "what a removed admin sent goes with them");
    accept(&app, &alt, &back_door).await.assert_status(404);
    accept(&app, &ada, &friend).await.assert_status(404);
    assert_eq!(role_of(acme, &alt).await?, None);
    assert_eq!(role_of(acme, &ada).await?, None);

    // Demoted rather than removed: an invitation sent before stops counting, even one that escaped the sweep
    join(acme, &mallory, "admin", "invite").await?;
    let sent_before = invite(&app, &mallory, "ada@example.com", "admin").await;
    let mallory_id = mallory.id;
    db::query!("UPDATE memberships SET role = 'member' WHERE organization_id = {acme} AND user_id = {mallory_id}")
        .update()
        .await?;
    accept(&app, &ada, &sent_before).await.assert_status(404);
    assert_eq!(role_of(acme, &ada).await?, None, "the sender is no admin any more");

    // One from an admin still counts
    let welcome = invite(&app, &grace, "ada@example.com", "member").await;
    accept(&app, &ada, &welcome).await.assert_ok();
    assert_eq!(role_of(acme, &ada).await?.as_deref(), Some("member"));
    Ok(())
}

/// sc-10758: demoting an admin through the members page withdraws what they sent; removing someone withdraws what was
/// sent to them.
#[laravel::test]
async fn changing_a_member_withdraws_their_invitations(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let grace = person("Grace", "grace@example.com").await?;
    let bob = person("Bob", "bob@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    join(acme, &grace, "admin", "created").await?;
    join(acme, &bob, "admin", "invite").await?;
    join(acme, &ada, "member", "invite").await?;
    invite(&app, &bob, "someone@example.com", "member").await;
    // An admin invitation for Ada (who has an account) waits for her
    invite(&app, &grace, "ada@example.com", "admin").await;
    let pending = || async {
        db::query!("SELECT string_agg(email, ',' ORDER BY email) FROM invitations WHERE organization_id = {acme}")
            .scalar::<Option<String>>()
            .await
    };
    app.patch(format!("/api/ui/orgs/acme/members/{}", bob.pid))
        .acting_as(&grace)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "role": "member" }))
        .await
        .assert_ok();
    assert_eq!(pending().await?.flatten().as_deref(), Some("ada@example.com"), "Bob's went with his admin role");
    app.delete(format!("/api/ui/orgs/acme/members/{}", ada.pid))
        .acting_as(&grace)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_ok();
    assert_eq!(pending().await?.flatten(), None, "removing Ada withdraws the one waiting for her");
    Ok(())
}

/// sc-10758: an invitation recorded for an account is that account's alone, even if someone else now holds the GitHub
/// login or the address it was sent to.
#[laravel::test]
async fn an_invitation_for_an_account_is_that_accounts_alone(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let grace = person("Grace", "grace@example.com").await?;
    let ada = person("Ada", "ada@example.com").await?;
    join(acme, &grace, "admin", "created").await?;
    let ada_id = ada.id;
    db::query!(
        "INSERT INTO identities (user_id, forge, site, forge_user_id, login, created_at, updated_at) \
         VALUES ({ada_id}, 'github', '', 'gh-1', 'ada-gh', now(), now())"
    )
    .insert()
    .await?;
    let id = invite(&app, &grace, "@ada-gh", "member").await;
    // Ada renames her GitHub account, and someone else signs up holding her old login
    db::query!("UPDATE identities SET login = 'ada-new' WHERE user_id = {ada_id}").update().await?;
    let eve = person("Eve", "eve@example.com").await?;
    let eve_id = eve.id;
    db::query!(
        "INSERT INTO identities (user_id, forge, site, forge_user_id, login, created_at, updated_at) \
         VALUES ({eve_id}, 'github', '', 'gh-2', 'ada-gh', now(), now())"
    )
    .insert()
    .await?;
    let eves = app.get("/api/ui/invitations").acting_as(&eve).await;
    eves.assert_ok().assert_json_path("invitations", json!([]));
    accept(&app, &eve, &id).await.assert_status(404);
    accept(&app, &ada, &id).await.assert_ok();
    assert_eq!(role_of(acme, &ada).await?.as_deref(), Some("member"));
    Ok(())
}
