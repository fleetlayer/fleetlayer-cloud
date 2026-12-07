//! The terms (`app::auth::terms`): with a version set, `/api/ui/me` says whether the person accepted it and the
//! newest earlier one they did; accepting records it for them and the organizations they're an admin of.

use app::models::User;
use app::testing::fixtures;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;

fn with_terms() -> Application {
    app::testing::configure()
        .with_envs([
            ("FLEETLAYER_TERMS_VERSION", "2026-12-07"),
            ("FLEETLAYER_TERMS_URL", "https://fleetlayer.test/terms"),
            ("FLEETLAYER_PRIVACY_URL", "https://fleetlayer.test/privacy"),
            ("FLEETLAYER_DPA_URL", "https://fleetlayer.test/dpa"),
        ])
        .create()
}

fn accept(app: &Application, who: &User, version: &str) -> laravel::testing::TestRequest {
    app.post("/api/ui/terms").acting_as(who).header("sec-fetch-site", "same-origin").json(json!({ "version": version }))
}

#[laravel::test]
async fn without_a_version_nothing_is_asked(app: Application) -> laravel::Result<()> {
    let ada = create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: false }).await?;
    app.get("/api/ui/me").acting_as(&ada).await.assert_ok().assert_json_path("terms", serde_json::Value::Null);
    accept(&app, &ada, "2026-12-07").await.assert_status(404);
    Ok(())
}

#[laravel::test(app = with_terms)]
async fn a_person_accepts_for_themselves_and_the_organizations_they_run(app: Application) -> laravel::Result<()> {
    let ada = create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: false }).await?;
    let (acme, globex) = (fixtures::organization("acme").await?, fixtures::organization("globex").await?);
    fixtures::member(&acme, &ada, "admin").await?;
    fixtures::member(&globex, &ada, "member").await?;
    let id = ada.id;
    db::query!("INSERT INTO terms_acceptances (user_id, version) VALUES ({id}, '2026-01-01')").insert().await?;

    let me = app.get("/api/ui/me").acting_as(&ada).await;
    me.assert_ok()
        .assert_json_path("terms.accepted", false)
        .assert_json_path("terms.accepted_before", "2026-01-01")
        .assert_json_path("terms.dpa_url", "https://fleetlayer.test/dpa");
    accept(&app, &ada, "2026-01-01").await.assert_status(409);
    accept(&app, &ada, "2026-12-07").await.assert_ok();
    accept(&app, &ada, "2026-12-07").await.assert_ok();
    app.get("/api/ui/me").acting_as(&ada).await.assert_json_path("terms.accepted", true);

    let orgs: Vec<String> = db::query!(
        "SELECT COALESCE(o.slug, '-') FROM terms_acceptances t LEFT JOIN organizations o ON o.id = t.organization_id \
         WHERE t.version = '2026-12-07' ORDER BY 1"
    )
    .select_as()
    .await?;
    assert_eq!(orgs, vec!["-", "acme"], "once each: themselves and the organization they're an admin of");
    Ok(())
}

#[test]
fn a_version_needs_the_three_addresses() {
    let terms = app::config::Terms {
        version: Some("2026-12-07".into()),
        terms_url: Some("https://fleetlayer.test/terms".into()),
        privacy_url: None,
        dpa_url: Some("https://fleetlayer.test/dpa".into()),
        changes_url: None,
    };
    assert!(terms.check().is_err());
    assert!(app::config::Terms { version: None, ..terms }.check().is_ok());
}
