//! Asking for a hosted plane (sc-9535): only with `FLEETLAYER_ONBOARDING` on; an admin asks, once per organization;
//! names are checked and unique across organizations; members see the request, outsiders get a 404.

use app::models::User;
use app::testing::fixtures;
use laravel::db;
use laravel::http::client;
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;

fn onboarding() -> Application {
    app::testing::configure().with_env("FLEETLAYER_ONBOARDING", "true").create()
}

async fn user(name: &str) -> laravel::Result<User> {
    let email = format!("{}@example.com", name.to_lowercase());
    create!(User { pid: laravel::str::uuid7(), name: name, email: email, staff: false }).await
}

#[laravel::test]
async fn off_by_default(app: Application) -> laravel::Result<()> {
    let ada = user("Ada").await?;
    let org = fixtures::organization("acme").await?;
    fixtures::member(&org, &ada, "admin").await?;
    app.get("/api/ui/orgs/acme/planes").acting_as(&ada).await.assert_status(404);
    app.get("/api/ui/plane-names/acme").acting_as(&ada).await.assert_status(404);
    app.post("/api/ui/orgs/acme/planes")
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "name": "acme", "region": "eu" }))
        .await
        .assert_status(404);
    Ok(())
}

#[laravel::test(app = onboarding)]
async fn an_admin_asks_for_the_organizations_plane(app: Application) -> laravel::Result<()> {
    let ada = user("Ada").await?;
    let bob = user("Bob").await?;
    let eve = user("Eve").await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &ada, "admin").await?;
    fixtures::member(&acme, &bob, "member").await?;
    let other = fixtures::organization("other").await?;
    fixtures::member(&other, &eve, "admin").await?;
    let ask = |who: &User, org: &str, name: &str, region: &str| {
        app.post(format!("/api/ui/orgs/{org}/planes"))
            .acting_as(who)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "name": name, "region": region }))
    };

    let page = app.get("/api/ui/orgs/acme/planes").acting_as(&ada).await;
    page.assert_ok().assert_json_path("can_create", true).assert_json_path("domain", "fleetlayer.cloud");
    assert_eq!(page.json()["planes"], json!([]));
    assert_eq!(page.json()["regions"][0]["key"], "eu");
    app.get("/api/ui/orgs/acme/planes").acting_as(&bob).await.assert_ok().assert_json_path("can_create", false);
    app.get("/api/ui/orgs/acme/planes").acting_as(&eve).await.assert_status(404);

    ask(&bob, "acme", "acme", "eu").await.assert_status(403);
    ask(&eve, "acme", "acme", "eu").await.assert_status(404);
    ask(&ada, "acme", "www", "eu").await.assert_status(422);
    ask(&ada, "acme", "Acme", "eu").await.assert_status(422);
    ask(&ada, "acme", "acme", "us").await.assert_status(422);

    let made = ask(&ada, "acme", "acme", "eu").await;
    made.assert_ok()
        .assert_json_path("plane.name", "acme")
        .assert_json_path("plane.address", "acme.fleetlayer.cloud")
        .assert_json_path("plane.state", "requested")
        .assert_json_path("plane.region", "eu");
    let creator: Option<String> =
        db::query!("SELECT u.name FROM planes p JOIN users u ON u.id = p.created_by WHERE p.name = 'acme'")
            .scalar()
            .await?;
    assert_eq!(creator.as_deref(), Some("Ada"));

    // One per organization, and a name belongs to one plane across every organization.
    ask(&ada, "acme", "acme-two", "eu").await.assert_status(409);
    ask(&eve, "other", "acme", "eu").await.assert_status(409);
    ask(&eve, "other", "other", "eu").await.assert_ok();

    let page = app.get("/api/ui/orgs/acme/planes").acting_as(&bob).await;
    page.assert_ok().assert_json_path("can_create", false).assert_json_path("planes.0.name", "acme");
    app.get("/api/ui/orgs/acme/planes").acting_as(&ada).await.assert_ok().assert_json_path("can_create", false);
    Ok(())
}

#[laravel::test(app = onboarding)]
async fn the_name_check_says_whats_wrong(app: Application) -> laravel::Result<()> {
    let ada = user("Ada").await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &ada, "admin").await?;
    let check = async |name: &str| app.get(format!("/api/ui/plane-names/{name}")).acting_as(&ada).await.json();

    assert_eq!(check("acme").await, json!({ "available": true, "problem": null }));
    for bad in ["ab", "1acme", "acme-", "ac--me", "www", "a_b", &"a".repeat(41)] {
        let answer = check(bad).await;
        assert_eq!(answer["available"], false, "{bad}");
        assert!(answer["problem"].is_string(), "{bad}: {answer}");
    }
    app.post("/api/ui/orgs/acme/planes")
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "name": "acme", "region": "eu" }))
        .await
        .assert_ok();
    assert_eq!(check("acme").await, json!({ "available": false, "problem": "that name is taken" }));
    app.get("/api/ui/plane-names/acme").header("accept", "application/json").await.assert_status(401);
    Ok(())
}

#[test]
fn names_are_dns_labels() {
    use app::planes::name_problem;
    assert_eq!(name_problem("my-team-2"), None);
    assert_eq!(name_problem(&"a".repeat(40)), None);
    for bad in ["", "ab", "-ab", "ab-", "a--b", "Ab", "ab.c", "ab c", "app", "dash", "hooks"] {
        assert!(name_problem(bad).is_some(), "{bad}");
    }
    // The provisioner's own reserved names are the app's too (hosted ingress), and names that read as IDNs (xn--) are refused
    for reserved in ["accounts", "blog", "control", "email", "hostmaster", "signup", "webmaster", "xn--80ak6aa92e"] {
        assert!(name_problem(reserved).is_some(), "{reserved}");
    }
}

/// An admin who runs their own plane says so, and the app stops offering a hosted one until they change their mind.
#[laravel::test(app = onboarding)]
async fn an_admin_chooses_self_hosted(app: Application) -> laravel::Result<()> {
    let ada = user("Ada").await?;
    let bob = user("Bob").await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &ada, "admin").await?;
    fixtures::member(&acme, &bob, "member").await?;
    let choose = |who: &User, self_hosted: bool| {
        app.put("/api/ui/orgs/acme/plane-choice")
            .acting_as(who)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "self_hosted": self_hosted }))
    };
    app.get("/api/ui/orgs/acme/planes").acting_as(&ada).await.assert_ok().assert_json_path("self_hosted", false);
    choose(&bob, true).await.assert_status(403);
    choose(&ada, true).await.assert_ok();
    app.get("/api/ui/orgs/acme/planes").acting_as(&bob).await.assert_ok().assert_json_path("self_hosted", true);
    choose(&ada, false).await.assert_ok();
    app.get("/api/ui/orgs/acme/planes").acting_as(&ada).await.assert_ok().assert_json_path("self_hosted", false);

    // Once a hosted plane is asked for, self-hosted isn't the choice any more.
    app.post("/api/ui/orgs/acme/planes")
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "name": "acme", "region": "eu" }))
        .await
        .assert_ok();
    choose(&ada, true).await.assert_status(409);
    Ok(())
}

/// Staff see every plane asked for and release a held name, which is recorded; a running plane's name stays.
#[laravel::test(app = onboarding)]
async fn staff_release_a_held_name(app: Application) -> laravel::Result<()> {
    let ada = user("Ada").await?;
    let sam = create!(User { pid: laravel::str::uuid7(), name: "Sam", email: "sam@example.com", staff: true }).await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &ada, "admin").await?;
    app.post("/api/ui/orgs/acme/planes")
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "name": "google", "region": "eu" }))
        .await
        .assert_ok();

    app.get("/api/ui/staff/planes").acting_as(&ada).await.assert_status(404);
    let list = app.get("/api/ui/staff/planes").acting_as(&sam).await;
    list.assert_ok()
        .assert_json_path("planes.0.name", "google")
        .assert_json_path("planes.0.organization.slug", "acme")
        .assert_json_path("planes.0.created_by", "Ada")
        .assert_json_path("planes.0.releasable", true);
    let id = list.json()["planes"][0]["id"].as_str().unwrap_or_default().to_string();
    let release = |who: &User| {
        app.delete(format!("/api/ui/staff/planes/{id}")).acting_as(who).header("sec-fetch-site", "same-origin")
    };

    release(&ada).await.assert_status(404);
    db::query!("UPDATE planes SET state = 'ready'").update().await?;
    release(&sam).await.assert_status(409);
    // Failed, or asked for at the provisioner: the provisioner holds the name for this plane
    db::query!("UPDATE planes SET state = 'failed'").update().await?;
    release(&sam).await.assert_status(409);
    db::query!("UPDATE planes SET state = 'requested', sent_at = now()").update().await?;
    release(&sam).await.assert_status(409);
    app.get("/api/ui/staff/planes").acting_as(&sam).await.assert_json_path("planes.0.releasable", false);
    db::query!("UPDATE planes SET sent_at = NULL").update().await?;
    release(&sam).await.assert_ok();
    release(&sam).await.assert_status(404);

    app.get("/api/ui/plane-names/google").acting_as(&ada).await.assert_ok().assert_json_path("available", true);
    let audit: Option<String> = db::query!(
        "SELECT arguments->>'name' FROM admin_audit WHERE tool = 'planes.release_name' AND user_id = (SELECT id FROM users WHERE name = 'Sam')"
    )
    .scalar()
    .await?;
    assert_eq!(audit.as_deref(), Some("google"));
    app.get("/api/ui/orgs/acme/planes").acting_as(&ada).await.assert_ok().assert_json_path("can_create", true);
    Ok(())
}

async fn token(user: &User, token: &str) -> laravel::Result<()> {
    let (id, hash, shown) = (user.id, app::models::token_hash(token), token[..10].to_string());
    db::query!(
        "INSERT INTO user_tokens (user_id, name, token_hash, token_prefix, created_at, updated_at) \
         VALUES ({id}, 'script', {hash}, {shown}, now(), now())"
    )
    .insert()
    .await?;
    Ok(())
}

#[laravel::test(app = onboarding)]
async fn a_lapsed_organization_cant_ask_for_a_plane(app: Application) -> laravel::Result<()> {
    let ada = user("Ada").await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &ada, "admin").await?;
    let id = acme.id;
    db::query!("UPDATE organizations SET trial_ends_at = now() - interval '1 day' WHERE id = {id}").update().await?;
    let ask = || {
        app.post("/api/ui/orgs/acme/planes")
            .acting_as(&ada)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "name": "acme", "region": "eu" }))
    };
    let refused = ask().await;
    refused.assert_status(402);
    assert!(refused.text().contains("trial is over"), "{}", refused.text());
    // Paid up again: it goes through
    db::query!(
        "UPDATE organizations SET stripe_subscription_id = 'sub_1', subscription_status = 'active', plan = 'cloud' \
         WHERE id = {id}"
    )
    .update()
    .await?;
    ask().await.assert_ok().assert_json_path("plane.state", "requested");
    Ok(())
}

#[laravel::test(app = onboarding)]
async fn a_deleted_planes_name_is_free_again(app: Application) -> laravel::Result<()> {
    let ada = user("Ada").await?;
    let eve = user("Eve").await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &ada, "admin").await?;
    let other = fixtures::organization("other").await?;
    fixtures::member(&other, &eve, "admin").await?;
    let ask = |who: &User, org: &str| {
        app.post(format!("/api/ui/orgs/{org}/planes"))
            .acting_as(who)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "name": "shared", "region": "eu" }))
    };
    let made = ask(&ada, "acme").await;
    made.assert_ok();
    let pid = made.json()["plane"]["id"].as_str().expect("an id").to_string();
    app.get(format!("/api/ui/orgs/acme/planes/{pid}"))
        .acting_as(&ada)
        .await
        .assert_ok()
        .assert_json_path("plane.name", "shared");
    app.get(format!("/api/ui/orgs/other/planes/{pid}")).acting_as(&eve).await.assert_status(404);
    ask(&eve, "other").await.assert_status(409);

    // Deleted after its cell was asked for: the name stays held until the cell is gone
    db::query!("UPDATE planes SET deleted_at = now(), sent_at = now() WHERE pid = {pid}::uuid").update().await?;
    app.get("/api/ui/plane-names/shared").acting_as(&eve).await.assert_json_path("available", false);
    ask(&eve, "other").await.assert_status(409);
    db::query!("UPDATE planes SET sent_at = NULL WHERE pid = {pid}::uuid").update().await?;
    app.get(format!("/api/ui/orgs/acme/planes/{pid}")).acting_as(&ada).await.assert_status(404);
    let page = app.get("/api/ui/orgs/acme/planes").acting_as(&ada).await;
    assert_eq!(page.json()["planes"], json!([]));
    page.assert_json_path("can_create", true);
    app.get("/api/ui/plane-names/shared").acting_as(&eve).await.assert_json_path("available", true);
    ask(&eve, "other").await.assert_ok().assert_json_path("plane.name", "shared");
    Ok(())
}

#[laravel::test(app = onboarding)]
async fn the_customer_api_lists_asks_for_and_shows_planes(app: Application) -> laravel::Result<()> {
    let ada = user("Ada").await?;
    let bob = user("Bob").await?;
    let eve = user("Eve").await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &ada, "admin").await?;
    fixtures::member(&acme, &bob, "member").await?;
    token(&ada, "flc_ada-plane-token").await?;
    token(&bob, "flc_bob-plane-token").await?;
    token(&eve, "flc_eve-plane-token").await?;
    let bearer = |t: &str| format!("Bearer {t}");

    app.get("/api/v1/orgs/acme/planes").await.assert_status(401);
    app.get("/api/v1/orgs/acme/planes").header("authorization", bearer("flc_eve-plane-token")).await.assert_status(404);
    let list = app.get("/api/v1/orgs/acme/planes").header("authorization", bearer("flc_bob-plane-token")).await;
    list.assert_ok();
    assert_eq!(list.json()["planes"], json!([]));

    let post = |t: &str, body: serde_json::Value| {
        app.post("/api/v1/orgs/acme/planes").header("authorization", bearer(t)).json(body)
    };
    post("flc_bob-plane-token", json!({ "name": "acme" }))
        .await
        .assert_status(403)
        .assert_json_path("error", "forbidden");
    post("flc_ada-plane-token", json!({ "name": "acme", "extra": 1 })).await.assert_status(422);
    post("flc_ada-plane-token", json!({ "name": "-bad" }))
        .await
        .assert_status(422)
        .assert_json_path("error", "invalid");
    let made = post("flc_ada-plane-token", json!({ "name": "acme" })).await;
    made.assert_ok()
        .assert_json_path("plane.state", "requested")
        .assert_json_path("plane.region", "eu")
        .assert_json_path("plane.address", "acme.fleetlayer.cloud");
    post("flc_ada-plane-token", json!({ "name": "acme-2" })).await.assert_status(409);

    let pid = made.json()["plane"]["id"].as_str().expect("an id").to_string();
    app.get(format!("/api/v1/orgs/acme/planes/{pid}"))
        .header("authorization", bearer("flc_bob-plane-token"))
        .await
        .assert_ok()
        .assert_json_path("plane.name", "acme");
    app.get("/api/v1/orgs/acme/planes/not-a-uuid")
        .header("authorization", bearer("flc_bob-plane-token"))
        .await
        .assert_status(404);

    // Deleting needs a device's signature: refused for now, and the plane stays
    app.delete(format!("/api/v1/orgs/acme/planes/{pid}"))
        .header("authorization", bearer("flc_ada-plane-token"))
        .await
        .assert_status(403)
        .assert_json_path("error", "device_signature_required");
    let deleted: Option<bool> =
        db::query!("SELECT deleted_at IS NOT NULL FROM planes WHERE pid = {pid}::uuid").scalar().await?;
    assert_eq!(deleted, Some(false));

    // Another organization's admin sees none of it, by ID either
    let other = fixtures::organization("other").await?;
    fixtures::member(&other, &eve, "admin").await?;
    app.get(format!("/api/v1/orgs/other/planes/{pid}"))
        .header("authorization", bearer("flc_eve-plane-token"))
        .await
        .assert_status(404);
    app.delete(format!("/api/v1/orgs/other/planes/{pid}"))
        .header("authorization", bearer("flc_eve-plane-token"))
        .await
        .assert_status(404);

    // Lapsed: 402 through the API too
    let other_id = other.id;
    db::query!("UPDATE organizations SET trial_ends_at = now() - interval '1 day' WHERE id = {other_id}")
        .update()
        .await?;
    app.post("/api/v1/orgs/other/planes")
        .header("authorization", bearer("flc_eve-plane-token"))
        .json(json!({ "name": "other" }))
        .await
        .assert_status(402)
        .assert_json_path("error", "payment_required");
    Ok(())
}

#[laravel::test]
async fn the_customer_api_is_off_without_onboarding(app: Application) -> laravel::Result<()> {
    let ada = user("Ada").await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &ada, "admin").await?;
    token(&ada, "flc_ada-plane-token").await?;
    app.get("/api/v1/orgs/acme/planes").header("authorization", "Bearer flc_ada-plane-token").await.assert_status(404);
    Ok(())
}

fn with_cells() -> Application {
    app::testing::with_cells().create()
}

#[laravel::test(app = with_cells)]
async fn an_admin_gets_a_setup_code_for_a_running_plane_until_its_set_up(app: Application) -> laravel::Result<()> {
    let ada = user("Ada").await?;
    let bob = user("Bob").await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &ada, "admin").await?;
    fixtures::member(&acme, &bob, "member").await?;
    let org_id = acme.id;
    let pid: String = db::query!(
        "INSERT INTO planes (pid, organization_id, name, region, state, waiting_for_owner) \
         VALUES (gen_random_uuid(), {org_id}, 'acme', 'eu', 'creating', false) RETURNING pid::text"
    )
    .scalar()
    .await?
    .expect("a plane");
    let code = format!("frs_{}", "q".repeat(32));
    let fake = client::fake().with(
        "provisioner.test:7701/v1/cells/acme/setup-code",
        client::sequence()
            .push(json!({ "setup_code": code }))
            .push(client::response().status(409).json(json!({ "error": "set up" }))),
    );
    let ask = |who: &User| {
        app.post(format!("/api/ui/orgs/acme/planes/{pid}/setup-code"))
            .acting_as(who)
            .header("sec-fetch-site", "same-origin")
    };
    // With a provisioner, hosted planes are open: the page says a kept name is being started (sc-10922)
    app.get("/api/ui/orgs/acme/planes").acting_as(&ada).await.assert_ok().assert_json_path("hosted_open", true);

    // Not running yet
    ask(&ada).await.assert_status(409);
    db::query!("UPDATE planes SET state = 'ready', waiting_for_owner = true").update().await?;
    let page = app.get("/api/ui/orgs/acme/planes").acting_as(&bob).await;
    assert_eq!(
        page.json()["planes"][0]["setup"],
        json!({ "plane_id": null, "waiting_for_owner": true, "has_root": false, "own_policy": false, "codes_by": null })
    );
    assert_eq!(page.json()["planes"][0]["hooks_url"], serde_json::Value::Null);
    assert_eq!(page.json()["planes"][0]["dashboard_url"], serde_json::Value::Null);
    // Before its cell publishes an address, it's shown at the name it's kept under (sc-10918)
    assert_eq!(page.json()["planes"][0]["api_url"], serde_json::Value::Null);
    assert_eq!(page.json()["planes"][0]["address"], "acme.fleetlayer.cloud");
    db::query!(
        "UPDATE planes SET api_url = 'https://acme.eu.cells.example', \
           hooks_url = 'https://hooks-acme.fleetlayer.cloud', dashboard_url = 'https://dash-acme.fleetlayer.cloud'"
    )
    .update()
    .await?;
    let page = app.get("/api/ui/orgs/acme/planes").acting_as(&bob).await;
    assert_eq!(page.json()["planes"][0]["hooks_url"], "https://hooks-acme.fleetlayer.cloud");
    assert_eq!(page.json()["planes"][0]["dashboard_url"], "https://dash-acme.fleetlayer.cloud");
    // Once it does, that's the address, never one built from the name
    assert_eq!(page.json()["planes"][0]["api_url"], "https://acme.eu.cells.example");
    assert_eq!(page.json()["planes"][0]["address"], "acme.eu.cells.example");

    ask(&bob).await.assert_status(403);
    let answer = ask(&ada).await;
    answer.assert_ok().assert_json_path("setup_code", code.as_str());
    assert_eq!(answer.header("cache-control"), Some("no-store"));
    assert!(answer.json()["usable_at"].as_str().is_some_and(|t| t.ends_with('Z')), "{}", answer.json());
    assert_eq!(fake.sent().len(), 1, "the member's refusal never reached the provisioner");
    let stored: Option<i64> =
        db::query!("SELECT count(*) FROM planes WHERE row_to_json(planes)::text LIKE '%' || {code} || '%'")
            .scalar()
            .await?;
    assert_eq!(stored, Some(0), "the code isn't stored");
    // One every 20 seconds per plane, without asking the provisioner
    ask(&ada).await.assert_status(429);
    assert_eq!(fake.sent().len(), 1);
    db::query!("UPDATE planes SET setup_code_at = now() - interval '1 minute'").update().await?;

    // The provisioner says it's set up (the sync hasn't caught up): a 409, and the page stops offering one
    ask(&ada).await.assert_status(409);
    let page = app.get("/api/ui/orgs/acme/planes").acting_as(&ada).await;
    assert_eq!(page.json()["planes"][0]["setup"]["waiting_for_owner"], false);
    // Once the app knows the plane is set up, it doesn't ask
    let id = format!("fp_{}", "a".repeat(26));
    db::query!("UPDATE planes SET plane_id = {id}, setup_code_at = NULL").update().await?;
    let sent = fake.sent().len();
    ask(&ada).await.assert_status(409);
    assert_eq!(fake.sent().len(), sent);
    Ok(())
}

/// sc-10760: only the admin who asked for a plane gets its setup codes while they're an admin, so another admin can't
/// set up its root first or keep replacing their code; once they aren't, any admin can.
#[laravel::test(app = with_cells)]
async fn only_whoever_asked_for_the_plane_gets_its_setup_codes(app: Application) -> laravel::Result<()> {
    let ada = user("Ada").await?;
    let cara = user("Cara").await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &ada, "admin").await?;
    fixtures::member(&acme, &cara, "admin").await?;
    let (org_id, ada_id) = (acme.id, ada.id);
    let pid: String = db::query!(
        "INSERT INTO planes (pid, organization_id, name, region, state, waiting_for_owner, created_by) \
         VALUES (gen_random_uuid(), {org_id}, 'acme', 'eu', 'ready', true, {ada_id}) RETURNING pid::text"
    )
    .scalar()
    .await?
    .expect("a plane");
    let fake = client::fake().with(
        "provisioner.test:7701/v1/cells/acme/setup-code",
        json!({ "setup_code": format!("frs_{}", "q".repeat(32)) }),
    );
    let ask = |who: &User| {
        app.post(format!("/api/ui/orgs/acme/planes/{pid}/setup-code"))
            .acting_as(who)
            .header("sec-fetch-site", "same-origin")
    };
    let holder = |page: TestResponse| page.json()["planes"][0]["setup"]["codes_by"].clone();
    assert_eq!(
        holder(app.get("/api/ui/orgs/acme/planes").acting_as(&cara).await),
        json!({ "name": "Ada", "you": false })
    );
    assert_eq!(
        holder(app.get("/api/ui/orgs/acme/planes").acting_as(&ada).await),
        json!({ "name": "Ada", "you": true })
    );

    let refused = ask(&cara).await;
    refused.assert_status(403);
    assert!(refused.text().contains("only Ada, who asked for this plane"), "{}", refused.text());
    assert!(fake.sent().is_empty(), "the refusal never reached the provisioner");
    ask(&ada).await.assert_ok();

    // Ada is no longer an admin: any admin can
    db::query!("UPDATE memberships SET role = 'member' WHERE user_id = {ada_id}").update().await?;
    db::query!("UPDATE planes SET setup_code_at = NULL").update().await?;
    assert_eq!(holder(app.get("/api/ui/orgs/acme/planes").acting_as(&cara).await), serde_json::Value::Null);
    ask(&cara).await.assert_ok();
    Ok(())
}

#[laravel::test(app = onboarding)]
async fn no_setup_code_without_the_provisioner(app: Application) -> laravel::Result<()> {
    let ada = user("Ada").await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &ada, "admin").await?;
    let org_id = acme.id;
    let pid: String = db::query!(
        "INSERT INTO planes (pid, organization_id, name, region, state) \
         VALUES (gen_random_uuid(), {org_id}, 'acme', 'eu', 'ready') RETURNING pid::text"
    )
    .scalar()
    .await?
    .expect("a plane");
    app.post(format!("/api/ui/orgs/acme/planes/{pid}/setup-code"))
        .acting_as(&ada)
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_status(503);
    // Nor do hosted planes start: the page says they aren't running yet (sc-10922)
    app.get("/api/ui/orgs/acme/planes").acting_as(&ada).await.assert_ok().assert_json_path("hosted_open", false);
    Ok(())
}

/// sc-10757: a person's trial includes one hosted plane, whichever of their organizations asks for it; deleting it
/// after it was sent doesn't give another; paying lifts the limit for that organization.
#[laravel::test(app = onboarding)]
async fn a_trial_includes_one_plane_per_person(app: Application) -> laravel::Result<()> {
    let ada = user("Ada").await?;
    let first = app::auth::orgs::create_org(&ada, "first", "First").await?;
    let second = app::auth::orgs::create_org(&ada, "second", "Second").await?;
    let ask = |org: &str, name: &str| {
        app.post(format!("/api/ui/orgs/{org}/planes"))
            .acting_as(&ada)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "name": name, "region": "eu" }))
    };
    ask(&first, "first-plane").await.assert_ok();
    let refused = ask(&second, "second-plane").await;
    refused.assert_status(402);
    assert!(refused.text().contains("Your trial includes one hosted plane, and First has it."), "{}", refused.text());

    // Sent to the provisioner, then deleted: the trial's plane is still spent, in this organization too
    db::query!("UPDATE planes SET sent_at = now(), deleted_at = now() WHERE name = 'first-plane'").update().await?;
    ask(&second, "second-plane").await.assert_status(402);
    ask(&first, "first-again").await.assert_status(402);

    // Someone else's trial is their own
    let bob = user("Bob").await?;
    let bobs = app::auth::orgs::create_org(&bob, "bobs", "Bobs").await?;
    app.post(format!("/api/ui/orgs/{bobs}/planes"))
        .acting_as(&bob)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "name": "bobs-plane", "region": "eu" }))
        .await
        .assert_ok();

    // A subscription lifts it for that organization
    db::query!(
        "UPDATE organizations SET stripe_subscription_id = 'sub_1', subscription_status = 'trialing' WHERE slug = 'second'"
    )
    .update()
    .await?;
    ask(&second, "second-plane").await.assert_ok();
    Ok(())
}

#[laravel::test(app = onboarding)]
async fn two_trial_organizations_asking_at_once_get_one_plane(app: Application) -> laravel::Result<()> {
    use std::future::IntoFuture as _;
    let ada = user("Ada").await?;
    let first = app::auth::orgs::create_org(&ada, "first", "First").await?;
    let second = app::auth::orgs::create_org(&ada, "second", "Second").await?;
    let ask = |org: &str, name: &str| {
        app.post(format!("/api/ui/orgs/{org}/planes"))
            .acting_as(&ada)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "name": name, "region": "eu" }))
            .into_future()
    };
    let (a, b) = tokio::join!(ask(&first, "first-plane"), ask(&second, "second-plane"));
    let mut statuses = [a.status().as_u16(), b.status().as_u16()].map(|s| if s < 300 { 200 } else { s });
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 402], "{} / {}", a.text(), b.text());
    Ok(())
}

/// sc-10757: the trial is recorded on the organization, so an account an invitation admitted shares its admitter's
/// trial plane, and removing the creator's membership doesn't give the organization a trial of its own.
#[laravel::test(app = onboarding)]
async fn a_trial_plane_is_shared_with_whoever_your_invitations_admit(app: Application) -> laravel::Result<()> {
    let ada = user("Ada").await?;
    let first = app::auth::orgs::create_org(&ada, "first", "First").await?;
    let ask = |who: &User, org: &str, name: &str| {
        app.post(format!("/api/ui/orgs/{org}/planes"))
            .acting_as(who)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "name": name, "region": "eu" }))
    };
    ask(&ada, &first, "first-plane").await.assert_ok();

    // Someone Ada's invitation admitted
    let bob = user("Bob").await?;
    let (ada_id, bob_id) = (ada.id, bob.id);
    db::query!("UPDATE users SET admitted_by = {ada_id} WHERE id = {bob_id}").update().await?;
    let bobs = app::auth::orgs::create_org(&bob, "bobs", "Bobs").await?;
    let refused = ask(&bob, &bobs, "bobs-plane").await;
    refused.assert_status(402);
    assert!(refused.text().contains("and First has it"), "{}", refused.text());

    // Ada hands a new organization to Bob and leaves it: still her trial
    let second = app::auth::orgs::create_org(&ada, "second", "Second").await?;
    let org: app::models::Organization = app::models::Organization::find_or_fail(
        db::query!("SELECT id FROM organizations WHERE slug = {second}").scalar::<i64>().await?.expect("an id"),
    )
    .await?;
    fixtures::member(&org, &bob, "admin").await?;
    let org_id = org.id;
    db::query!("DELETE FROM memberships WHERE organization_id = {org_id} AND user_id = {ada_id}").delete().await?;
    ask(&bob, &second, "second-plane").await.assert_status(402);
    Ok(())
}

/// sc-10757: the organization made with each account shares its trial too: a person whose own organization has the
/// trial's plane gets none in another, and an account an invitation admitted gets none in its own.
#[laravel::test(app = onboarding)]
async fn personal_organizations_share_the_trial(app: Application) -> laravel::Result<()> {
    // What signing up does (the listener on a new user)
    let personal = |who: &User| {
        let who = who.clone();
        async move { app::models::Organization::create_personal(&who).await.map(|o| o.slug) }
    };
    let ask = |who: &User, org: &str, name: &str| {
        app.post(format!("/api/ui/orgs/{org}/planes"))
            .acting_as(who)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "name": name, "region": "eu" }))
    };
    let ada = user("Ada").await?;
    ask(&ada, &personal(&ada).await?, "ada-plane").await.assert_ok();
    let other = app::auth::orgs::create_org(&ada, "other", "Other").await?;
    ask(&ada, &other, "other-plane").await.assert_status(402);

    // Bob, admitted by Ada's invitation after his account (and its organization) was made
    let bob = user("Bob").await?;
    let bobs = personal(&bob).await?;
    app::auth::beta::admitted(bob.id, app::auth::beta::Admission::OrgInvitation(ada.id), None).await?;
    ask(&bob, &bobs, "bob-plane").await.assert_status(402);
    Ok(())
}
