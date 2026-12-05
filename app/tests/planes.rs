//! Asking for a hosted plane (sc-9535): only with `FLEETLAYER_ONBOARDING` on; an admin asks, once per organization;
//! names are checked and unique across organizations; members see the request, outsiders get a 404.

use app::models::User;
use app::testing::fixtures;
use laravel::db;
use laravel::model::create;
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
    for bad in ["", "ab", "-ab", "ab-", "a--b", "Ab", "ab.c", "ab c", "app"] {
        assert!(name_problem(bad).is_some(), "{bad}");
    }
}
