//! The invite-only beta and the new ways to sign in (sc-9501): staff invite a waitlist address; the invitation's link,
//! its own address, or an organization's invitation admits someone new while sign-ups are closed; Google sign-in; and
//! a sign-in link by email that works once.

use app::models::User;
use laravel::auth::social::{self, Provider};
use laravel::db;
use laravel::http::client;
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;

fn closed() -> Application {
    app::testing::configure().with_env("FLEETLAYER_WAITLIST", "true").create()
}

fn with_google() -> Application {
    app::testing::configure()
        .with_envs([
            ("FLEETLAYER_WAITLIST", "true"),
            ("GOOGLE_CLIENT_ID", "id"),
            ("GOOGLE_CLIENT_SECRET", "secret"),
            ("GITHUB_CLIENT_ID", "id"),
            ("GITHUB_CLIENT_SECRET", "secret"),
        ])
        .create()
}

fn form(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(k, v)| format!("{k}={}", url::form_urlencoded::byte_serialize(v.as_bytes()).collect::<String>()))
        .collect::<Vec<_>>()
        .join("&")
}

async fn post(app: &Application, path: &str, fields: &[(&str, &str)], cookies: Option<&TestResponse>) -> TestResponse {
    let mut request = app
        .post(path)
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(form(fields));
    if let Some(from) = cookies {
        request = request.with_cookies_from(from);
    }
    request.await
}

/// GitHub's API: one verified address.
fn github(address: &str) -> client::HttpFake {
    client::fake().with("api.github.com/user/emails*", json!([{ "email": address, "primary": true, "verified": true }]))
}

async fn staff() -> laravel::Result<User> {
    create!(User { pid: laravel::str::uuid7(), name: "Staff", email: "staff@example.com", staff: true }).await
}

/// A confirmed waitlist row for `email`: its pid.
async fn on_the_waitlist(email: &str) -> laravel::Result<String> {
    let (email, pid, hash) = (email.to_string(), laravel::str::uuid7().to_string(), laravel::str::random(20));
    db::query!(
        "INSERT INTO waitlist (pid, email, token_hash, confirmed_at) VALUES ({pid}::uuid, {email}, {hash}, now())"
    )
    .insert()
    .await?;
    Ok(pid)
}

/// The URL in the newest email of `kind` to `email`, from its data (`Kind` as JSON: `{variant: {field: …}}`).
async fn link_in(kind: &str, variant: &str, field: &str, email: &str) -> laravel::Result<String> {
    let (kind, variant, field, email) = (kind.to_string(), variant.to_string(), field.to_string(), email.to_string());
    let url: Option<String> = db::query!(
        "SELECT data->{variant}->>{field} FROM emails WHERE kind = {kind} AND recipient = {email} ORDER BY id DESC LIMIT 1"
    )
    .scalar()
    .await?;
    Ok(url.unwrap_or_else(|| panic!("no {kind} email to {email}")))
}

fn path_of(url: &str) -> String {
    let rest = url.split_once("://").expect("an absolute link").1;
    format!("/{}", rest.split_once('/').expect("a path").1)
}

/// Post a sign-in link's button, as its page does.
async fn use_link(app: &Application, link: &str, page: &TestResponse) -> TestResponse {
    let token = link.split("t=").nth(1).expect("a token");
    post(app, "/auth/email/sign-in", &[("t", token)], Some(page)).await
}

async fn emails(kind: &str, email: &str) -> laravel::Result<i64> {
    let (kind, email) = (kind.to_string(), email.to_string());
    Ok(db::query!("SELECT count(*) FROM emails WHERE kind = {kind} AND recipient = {email}")
        .scalar::<i64>()
        .await?
        .unwrap_or(0))
}

async fn waitlisted(email: &str) -> laravel::Result<i64> {
    let email = email.to_string();
    Ok(db::query!("SELECT count(*) FROM waitlist WHERE lower(email) = {email}").scalar::<i64>().await?.unwrap_or(0))
}

#[laravel::test(app = closed)]
async fn staff_invite_a_confirmed_waitlist_address(app: Application) -> laravel::Result<()> {
    let staff = staff().await?;
    let someone =
        create!(User { pid: laravel::str::uuid7(), name: "Someone", email: "someone@example.com", staff: false })
            .await?;
    let ada = on_the_waitlist("ada@example.com").await?;

    app.post(format!("/api/ui/staff/waitlist/{ada}/invite")).acting_as(&someone).await.assert_status(404);
    app.post(format!("/api/ui/staff/waitlist/{ada}/invite"))
        .acting_as(&staff)
        .await
        .assert_ok()
        .assert_json_path("email", "ada@example.com");
    assert_eq!(emails("beta_invite", "ada@example.com").await?, 1);
    let first = link_in("beta_invite", "BetaInvite", "join_url", "ada@example.com").await?;

    // The list shows it, and the CSV keeps its columns
    app.get("/api/ui/staff/waitlist")
        .acting_as(&staff)
        .await
        .assert_ok()
        .assert_json_path("invited", 1)
        .assert_json_path("joined", 0);
    let csv = app.get("/staff/waitlist.csv").acting_as(&staff).await;
    assert!(
        csv.text().starts_with("email,use_case,note,handle,source,github_login,created_at,confirmed_at\r\n"),
        "{}",
        csv.text()
    );

    // Again: a fresh link, and the old one stops working
    app.post(format!("/api/ui/staff/waitlist/{ada}/invite")).acting_as(&staff).await.assert_ok();
    let second = link_in("beta_invite", "BetaInvite", "join_url", "ada@example.com").await?;
    assert_ne!(first, second);
    app.get(path_of(&first)).await.assert_status(404).assert_see("doesn't work any more");
    app.get(path_of(&second)).await.assert_ok().assert_see("Welcome to the hosted Fleetlayer beta");

    // An unconfirmed address isn't invited
    let unconfirmed = laravel::str::uuid7().to_string();
    db::query!(
        "INSERT INTO waitlist (pid, email, token_hash) VALUES ({unconfirmed}::uuid, 'bob@example.com', 'h-bob')"
    )
    .insert()
    .await?;
    app.post(format!("/api/ui/staff/waitlist/{unconfirmed}/invite")).acting_as(&staff).await.assert_status(422);
    Ok(())
}

#[laravel::test(app = closed)]
async fn the_invitations_link_admits_whoever_follows_it_once(app: Application) -> laravel::Result<()> {
    let invited = app::auth::beta::invite("ada@work.example", None).await?;
    on_the_waitlist("ada@work.example").await?;
    let join = path_of(&link_in("beta_invite", "BetaInvite", "join_url", "ada@work.example").await?);

    // A different GitHub address than the invited one: the link is what admits
    let page = app.get(&join).await;
    page.assert_ok().assert_see("Welcome to the hosted Fleetlayer beta").assert_see("ada@work.example");
    // Someone who came by their invitation isn't asked whether they have one
    page.assert_dont_see("No invitation?");
    let _github = github("ada@home.example");
    let _social = social::fake().with(
        Provider::GITHUB,
        social::User::fake("gh-1").name("Ada").raw(json!({ "login": "ada" })).verified_email("ada@home.example"),
    );
    let done = app.get("/auth/github/callback").with_cookies_from(&page).await;
    done.assert_redirect_to("/");
    let user = User::first_where(User::email.eq("ada@home.example")).await?.expect("an account");
    let pid = invited.pid.clone();
    let accepted_by: Option<i64> =
        db::query!("SELECT accepted_by FROM beta_invites WHERE pid = {pid}::uuid").scalar().await?;
    assert_eq!(accepted_by, Some(user.id));
    assert_eq!(waitlisted("ada@work.example").await?, 0, "the invited address left the waitlist");

    // Spent: the link works no more, and a stranger with the old session isn't admitted
    app.get(&join).await.assert_status(404);
    let _github = github("eve@example.com");
    let _social = social::fake().with(
        Provider::GITHUB,
        social::User::fake("gh-2").name("Eve").raw(json!({ "login": "eve" })).verified_email("eve@example.com"),
    );
    app.get("/auth/github/callback").with_cookies_from(&page).await.assert_ok().assert_see("You're on the waitlist");
    assert!(User::first_where(User::email.eq("eve@example.com")).await?.is_none());
    Ok(())
}

#[laravel::test(app = closed)]
async fn an_invited_address_signs_up_without_the_link(app: Application) -> laravel::Result<()> {
    app::auth::beta::invite("ada@example.com", None).await?;
    let _github = github("ada@example.com");
    let _social = social::fake().with(
        Provider::GITHUB,
        social::User::fake("gh-1").name("Ada").raw(json!({ "login": "ada" })).verified_email("ada@example.com"),
    );
    app.get("/auth/github/callback").await.assert_redirect_to("/");
    assert!(User::first_where(User::email.eq("ada@example.com")).await?.is_some());
    Ok(())
}

#[laravel::test(app = closed)]
async fn an_expired_invitation_admits_nobody(app: Application) -> laravel::Result<()> {
    app::auth::beta::invite("ada@example.com", None).await?;
    let join = path_of(&link_in("beta_invite", "BetaInvite", "join_url", "ada@example.com").await?);
    db::query!("UPDATE beta_invites SET expires_at = now() - interval '1 minute'").update().await?;
    app.get(&join).await.assert_status(404);
    let _github = github("ada@example.com");
    let _social = social::fake().with(
        Provider::GITHUB,
        social::User::fake("gh-1").name("Ada").raw(json!({ "login": "ada" })).verified_email("ada@example.com"),
    );
    app.get("/auth/github/callback").await.assert_ok().assert_see("You're on the waitlist");

    // The prune deletes it a week after it expired
    db::query!("UPDATE beta_invites SET expires_at = now() - interval '8 days'").update().await?;
    let pruned = app::waitlist::prune().await?;
    assert_eq!(pruned.invites.invites, 1);
    assert_eq!(emails("beta_invite", "ada@example.com").await?, 0);
    Ok(())
}

/// A beta member: an account a staff beta invitation admitted, admin of an organization `slug`. Returns (user, org).
async fn beta_member(email: &str, slug: &str) -> laravel::Result<(User, i64)> {
    let user = create!(User { pid: laravel::str::uuid7(), name: "Member", email: email, staff: false }).await?;
    let org = app::testing::fixtures::organization(slug).await?;
    app::testing::fixtures::member(&org, &user, "admin").await?;
    let (uid, address) = (user.id, email.to_string());
    db::query!(
        "INSERT INTO beta_invites (pid, email, expires_at, accepted_by, accepted_at) \
         VALUES (gen_random_uuid(), {address}, now() + interval '1 day', {uid}, now())"
    )
    .insert()
    .await?;
    Ok((user, org.id))
}

/// An organization's invitation to the GitHub login `login` from `sender`.
async fn org_invite(org_id: i64, sender: i64, login: &str) -> laravel::Result<()> {
    db::query!(
        "INSERT INTO invitations (pid, organization_id, login, forge, role, invited_by) \
         VALUES (gen_random_uuid(), {org_id}, {login}, 'github', 'member', {sender})"
    )
    .insert()
    .await?;
    Ok(())
}

/// Signs in with GitHub as `login` (verified `address`); the account, if one was made.
async fn github_sign_in(app: &Application, uid: &str, login: &str, address: &str) -> laravel::Result<Option<User>> {
    let _github = github(address);
    let _social = social::fake().with(
        Provider::GITHUB,
        social::User::fake(uid).name(login).raw(json!({ "login": login })).verified_email(address),
    );
    app.get("/auth/github/callback").await;
    User::first_where(User::email.eq(address)).await
}

#[laravel::test(app = closed)]
async fn an_organizations_invitation_admits_a_teammate(app: Application) -> laravel::Result<()> {
    let (member, org_id) = beta_member("lead@example.com", "acme").await?;
    org_invite(org_id, member.id, "Grace").await?;
    let grace = github_sign_in(&app, "gh-3", "grace", "grace@example.com").await?.expect("an account");
    // The invitation waits for her to accept it, as ever
    app.get("/api/ui/invitations").acting_as(&grace).await.assert_json_path("invitations.0.organization.slug", "acme");
    let by: Option<i64> = {
        let gid = grace.id;
        db::query!("SELECT admitted_by FROM users WHERE id = {gid}").scalar().await?
    };
    assert_eq!(by, Some(member.id), "who admitted her is recorded, for the limit");
    Ok(())
}

/// sc-10757: only people a staff beta invitation admitted (or staff) admit others through their organizations'
/// invitations, at most `FLEETLAYER_BETA_ADMISSIONS_PER_PERSON` each; the rest wait on the waitlist, marked.
fn closed_with_two() -> Application {
    app::testing::configure()
        .with_envs([("FLEETLAYER_WAITLIST", "true"), ("FLEETLAYER_BETA_ADMISSIONS_PER_PERSON", "2")])
        .create()
}

#[laravel::test(app = closed_with_two)]
async fn invitations_admit_a_bounded_number_and_never_in_chains(app: Application) -> laravel::Result<()> {
    let (member, org_id) = beta_member("lead@example.com", "acme").await?;
    for login in ["one", "two", "three"] {
        org_invite(org_id, member.id, login).await?;
    }
    assert!(github_sign_in(&app, "gh-1", "one", "one@example.com").await?.is_some());
    let two = github_sign_in(&app, "gh-2", "two", "two@example.com").await?.expect("the second fits the limit");
    assert!(github_sign_in(&app, "gh-3", "three", "three@example.com").await?.is_none(), "over the limit of 2");
    let waiting: Option<String> =
        db::query!("SELECT invited_to FROM waitlist WHERE email = 'three@example.com'").scalar().await?;
    assert_eq!(waiting.as_deref(), Some("acme"), "staff see who invited them");

    // Someone an organization's invitation admitted can't admit others in turn
    let made = app::auth::orgs::create_org(&two, "twos", "Twos").await?;
    let twos: i64 = db::query!("SELECT id FROM organizations WHERE slug = {made}").scalar().await?.expect("an id");
    org_invite(twos, two.id, "four").await?;
    assert!(github_sign_in(&app, "gh-4", "four", "four@example.com").await?.is_none(), "no chains");

    // Staff's own invitations aren't limited
    let staff = staff().await?;
    app::testing::fixtures::member(&app::models::Organization::find_or_fail(org_id).await?, &staff, "admin").await?;
    org_invite(org_id, staff.id, "five").await?;
    assert!(github_sign_in(&app, "gh-5", "five", "five@example.com").await?.is_some());
    Ok(())
}

#[laravel::test(app = closed_with_two)]
async fn sign_ins_at_the_same_moment_cant_pass_the_admission_limit(_app: Application) -> laravel::Result<()> {
    use app::auth::beta::{Admission, claim, release};
    let (member, _) = beta_member("lead@example.com", "acme").await?;
    let mid = member.id;
    db::query!("UPDATE users SET beta_admissions = 1 WHERE id = {mid}").update().await?;
    let admission = Some(Admission::OrgInvitation(mid));
    let (a, b, c) = tokio::join!(claim(admission), claim(admission), claim(admission));
    let claimed: Vec<_> = [a?, b?, c?].into_iter().flatten().collect();
    assert_eq!(claimed, vec![Admission::OrgInvitation(mid)], "one place was left");

    // An account that couldn't be made gives its place back
    release(admission).await?;
    assert_eq!(claim(admission).await?, admission);
    Ok(())
}

#[laravel::test(app = closed)]
async fn an_invitation_admits_only_while_its_sender_is_an_admin_and_never_for_an_account(
    app: Application,
) -> laravel::Result<()> {
    let (member, org_id) = beta_member("lead@example.com", "acme").await?;
    org_invite(org_id, member.id, "grace").await?;
    let mid = member.id;
    db::query!("UPDATE memberships SET role = 'member' WHERE user_id = {mid}").update().await?;
    assert!(github_sign_in(&app, "gh-3", "grace", "grace@example.com").await?.is_none(), "its sender is no admin now");

    db::query!("UPDATE memberships SET role = 'admin' WHERE user_id = {mid}").update().await?;
    // Recorded for an existing account: someone new holding that login now isn't admitted by it
    let other =
        create!(User { pid: laravel::str::uuid7(), name: "Old", email: "old@example.com", staff: false }).await?;
    let oid = other.id;
    db::query!("UPDATE invitations SET for_user_id = {oid} WHERE organization_id = {org_id}").update().await?;
    assert!(github_sign_in(&app, "gh-9", "grace", "grace@example.com").await?.is_none());
    Ok(())
}

#[laravel::test]
async fn beta_invite_refuses_an_address_with_an_account(app: Application) -> laravel::Result<()> {
    let _ = app;
    create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: false }).await?;
    assert!(app::auth::beta::invite("Ada@Example.com", None).await.is_err());
    assert!(app::auth::beta::invite("not an address", None).await.is_err());
    Ok(())
}

#[laravel::test(app = with_google)]
async fn google_signs_in_by_its_id_and_links_a_verified_address(app: Application) -> laravel::Result<()> {
    app.get("/auth/providers")
        .await
        .assert_json(json!({ "forges": ["google", "github"], "email": true, "dev_login": false }));
    app.get("/login").await.assert_ok().assert_see("Continue with Google").assert_see("Continue with GitHub");

    let existing =
        create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: false }).await?;
    let _social = social::fake()
        .with(Provider::GOOGLE, social::User::fake("g-1").name("Ada L").verified_email("Ada@Example.com"));
    app.get("/auth/google/callback").await.assert_redirect_to("/");
    let eid = existing.id;
    let forge: Option<String> = db::query!("SELECT forge FROM identities WHERE user_id = {eid}").scalar().await?;
    assert_eq!(forge.as_deref(), Some("google"));
    assert_eq!(User::query().count().await?, 1);

    // An unverified address links nothing, and someone new and uninvited goes on the waitlist
    let _social = social::fake().with(Provider::GOOGLE, social::User::fake("g-2").unverified_email("ada@example.com"));
    app.get("/auth/google/callback").await.assert_ok().assert_see("Join the waitlist");
    assert_eq!(User::query().count().await?, 1);
    let _social = social::fake().with(Provider::GOOGLE, social::User::fake("g-3").verified_email("bob@example.com"));
    app.get("/auth/google/callback").await.assert_ok().assert_see("You're on the waitlist");
    let source: Option<String> =
        db::query!("SELECT source FROM waitlist WHERE email = 'bob@example.com'").scalar().await?;
    assert_eq!(source.as_deref(), Some("google"));
    Ok(())
}

#[laravel::test(app = closed)]
async fn an_emailed_link_signs_in_once(app: Application) -> laravel::Result<()> {
    let ada = create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: false }).await?;
    post(&app, "/auth/email", &[("email", "Ada@Example.com")], None).await.assert_ok().assert_see("Check your inbox");
    let link = path_of(&link_in("sign_in_link", "SignInLink", "url", "ada@example.com").await?);

    // Opening it changes nothing: a button posts it
    let page = app.get(&link).await;
    page.assert_ok().assert_see("Sign in as ada@example.com");
    let done = use_link(&app, &link, &page).await;
    done.assert_redirect_to("/");
    done.assert_cookie("fl_signed_in", "1");
    let me = app.get("/auth/session").with_cookies_from(&done).await;
    me.assert_json_path("signed_in", true);
    let id = ada.id;
    let verified: Option<bool> =
        db::query!("SELECT email_verified_at IS NOT NULL FROM users WHERE id = {id}").scalar().await?;
    assert_eq!(verified, Some(true), "the link proved the address");

    // Once only
    app.get(&link).await.assert_status(404);
    use_link(&app, &link, &page).await.assert_status(404);
    Ok(())
}

/// An organization's invitation whose sender can't admit anyone: asking for an emailed link puts the address on the
/// waitlist, marked with the organization, and its admins see the invitation waits for staff.
#[laravel::test(app = closed)]
async fn an_invitation_that_cant_admit_waitlists_its_emailed_address(app: Application) -> laravel::Result<()> {
    // Not admitted through a beta invitation of their own: they can't admit anyone
    let lead =
        create!(User { pid: laravel::str::uuid7(), name: "Lead", email: "lead@example.com", staff: false }).await?;
    let org = app::testing::fixtures::organization("acme").await?;
    app::testing::fixtures::member(&org, &lead, "admin").await?;
    let (org_id, lead_id) = (org.id, lead.id);
    db::query!(
        "INSERT INTO invitations (pid, organization_id, email, role, invited_by) \
         VALUES (gen_random_uuid(), {org_id}, 'new@example.com', 'member', {lead_id})"
    )
    .insert()
    .await?;
    let page = app.get("/api/ui/orgs/acme/members").acting_as(&lead).await;
    assert_eq!(page.json()["invitations"][0]["waits_for_staff"], true, "{}", page.json());

    post(&app, "/auth/email", &[("email", "new@example.com")], None).await.assert_ok().assert_see("Check your inbox");
    assert_eq!(emails("sign_in_link", "new@example.com").await?, 0, "no link: nothing admits them");
    assert_eq!(emails("waitlist_confirm", "new@example.com").await?, 1, "the waitlist tells them");
    let invited_to: Option<Option<String>> =
        db::query!("SELECT invited_to FROM waitlist WHERE email = 'new@example.com'").scalar().await?;
    assert_eq!(invited_to.flatten().as_deref(), Some("acme"), "staff see who invited them");

    // Once its sender can admit, it doesn't wait
    db::query!(
        "INSERT INTO beta_invites (pid, email, expires_at, accepted_by, accepted_at) \
         VALUES (gen_random_uuid(), 'lead@example.com', now() + interval '1 day', {lead_id}, now())"
    )
    .insert()
    .await?;
    let page = app.get("/api/ui/orgs/acme/members").acting_as(&lead).await;
    assert_eq!(page.json()["invitations"][0]["waits_for_staff"], false);
    Ok(())
}

#[laravel::test(app = closed)]
async fn a_link_goes_only_to_an_account_or_an_invitation(app: Application) -> laravel::Result<()> {
    // Someone new, not invited: the same page, and nothing sent or kept
    post(&app, "/auth/email", &[("email", "eve@example.com")], None).await.assert_ok().assert_see("Check your inbox");
    assert_eq!(emails("sign_in_link", "eve@example.com").await?, 0);
    let kept: Option<i64> =
        db::query!("SELECT count(*) FROM email_logins WHERE email = 'eve@example.com'").scalar().await?;
    assert_eq!(kept, Some(0), "an address that gets nothing isn't kept");

    // Invited: the link makes the account
    app::auth::beta::invite("ada@example.com", None).await?;
    post(&app, "/auth/email", &[("email", "ada@example.com"), ("return_to", "/account")], None).await.assert_ok();
    let link = path_of(&link_in("sign_in_link", "SignInLink", "url", "ada@example.com").await?);
    let page = app.get(&link).await;
    use_link(&app, &link, &page).await.assert_redirect_to("/account");
    let ada = User::first_where(User::email.eq("ada@example.com")).await?.expect("an account");
    assert!(ada.email_verified_at.is_some());
    assert_eq!(ada.signup_via.as_deref(), Some("email"));
    let accepted: Option<bool> =
        db::query!("SELECT accepted_at IS NOT NULL FROM beta_invites WHERE email = 'ada@example.com'").scalar().await?;
    assert_eq!(accepted, Some(true));
    Ok(())
}

#[laravel::test(app = closed)]
async fn a_link_from_the_invitations_page_carries_the_invitation(app: Application) -> laravel::Result<()> {
    app::auth::beta::invite("ada@work.example", None).await?;
    let join = path_of(&link_in("beta_invite", "BetaInvite", "join_url", "ada@work.example").await?);
    let page = app.get(&join).await;
    // Another address, asked for in the browser that opened the invitation, and opened in another browser
    post(&app, "/auth/email", &[("email", "ada@home.example")], Some(&page)).await.assert_ok();
    let link = path_of(&link_in("sign_in_link", "SignInLink", "url", "ada@home.example").await?);
    let elsewhere = app.get(&link).await;
    use_link(&app, &link, &elsewhere).await.assert_redirect_to("/");
    assert!(User::first_where(User::email.eq("ada@home.example")).await?.is_some());
    Ok(())
}

#[laravel::test(app = closed)]
async fn links_are_limited_per_address_and_expire(app: Application) -> laravel::Result<()> {
    create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: false }).await?;
    for _ in 0..3 {
        post(&app, "/auth/email", &[("email", "ada@example.com")], None).await.assert_ok();
    }
    post(&app, "/auth/email", &[("email", "ada@example.com")], None).await.assert_status(429);
    assert_eq!(emails("sign_in_link", "ada@example.com").await?, 3);
    // An address with no account reaches the same limit, so the limit says nothing about who has one
    for _ in 0..3 {
        post(&app, "/auth/email", &[("email", "nobody@example.com")], None).await.assert_ok();
    }
    post(&app, "/auth/email", &[("email", "Nobody@Example.com")], None).await.assert_status(429);

    let link = path_of(&link_in("sign_in_link", "SignInLink", "url", "ada@example.com").await?);
    db::query!("UPDATE email_logins SET expires_at = now() - interval '1 second'").update().await?;
    app.get(&link).await.assert_status(404).assert_see("doesn't work any more");

    db::query!("UPDATE email_logins SET created_at = now() - interval '2 days'").update().await?;
    let pruned = app::waitlist::prune().await?;
    assert_eq!(pruned.sign_in_links.links, 6);
    Ok(())
}

#[laravel::test]
async fn an_invitation_is_claimed_once(app: Application) -> laravel::Result<()> {
    let _ = app;
    use app::auth::beta::{Admission, claim, release};
    app::auth::beta::invite("ada@example.com", None).await?;
    let id: i64 = db::query!("SELECT id FROM beta_invites").scalar().await?.unwrap();
    assert_eq!(claim(Some(Admission::Invite(id))).await?, Some(Admission::Invite(id)));
    assert_eq!(claim(Some(Admission::Invite(id))).await?, None, "a second sign-up at the same moment is refused");
    release(Some(Admission::Invite(id))).await?;
    assert_eq!(claim(Some(Admission::Invite(id))).await?, Some(Admission::Invite(id)), "given back, it works again");
    Ok(())
}
