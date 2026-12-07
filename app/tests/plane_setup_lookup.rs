//! `GET /api/v1/planes/by-setup-code/{sha256}` (sc-10896): `fleetlayer plane root init` asks which plane ID the cell
//! holding its setup code reported, so it never roots a plane at an address that isn't the one its code belongs to.

use app::models::User;
use app::testing::fixtures;
use laravel::db;
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;
use sha2::{Digest as _, Sha256};

fn with_cells() -> Application {
    app::testing::with_cells().create()
}

fn sha(code: &str) -> String {
    hex::encode(Sha256::digest(code.as_bytes()))
}

#[laravel::test(app = with_cells)]
async fn the_cli_learns_the_plane_id_its_setup_code_belongs_to(app: Application) -> laravel::Result<()> {
    let ada = create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: false }).await?;
    let acme = fixtures::organization("acme").await?;
    fixtures::member(&acme, &ada, "admin").await?;
    let org_id = acme.id;
    let pid: String = db::query!(
        "INSERT INTO planes (pid, organization_id, name, region, state, waiting_for_owner) \
         VALUES (gen_random_uuid(), {org_id}, 'acme', 'eu', 'ready', true) RETURNING pid::text"
    )
    .scalar()
    .await?
    .expect("a plane");
    let (first, second) = (format!("frs_{}", "q".repeat(32)), format!("frs_{}", "r".repeat(32)));
    let _fake = client::fake().with(
        "provisioner.test:7701/v1/cells/acme/setup-code",
        client::sequence().push(json!({ "setup_code": first })).push(json!({ "setup_code": second })),
    );
    let new_code = async || -> laravel::Result<()> {
        db::query!("UPDATE planes SET setup_code_at = NULL").update().await?;
        app.post(format!("/api/ui/orgs/acme/planes/{pid}/setup-code"))
            .acting_as(&ada)
            .header("sec-fetch-site", "same-origin")
            .await
            .assert_ok();
        Ok(())
    };
    let lookup = |code: &str| app.get(format!("/api/v1/planes/by-setup-code/{}", sha(code)));

    new_code().await?;
    let answer = lookup(&first).await;
    answer.assert_ok();
    assert_eq!(answer.json(), json!({ "plane_id": null }), "not reported yet");
    assert_eq!(answer.header("cache-control"), Some("no-store"));

    // A new code replaces the old one here too
    new_code().await?;
    lookup(&first).await.assert_status(404);
    assert_eq!(lookup(&second).await.json(), json!({ "plane_id": null }));

    // The cells job records the ID the cell reported
    let id = format!("fp_{}", "a".repeat(26));
    db::query!("UPDATE planes SET plane_id = {id}").update().await?;
    assert_eq!(lookup(&second).await.json(), json!({ "plane_id": id }));

    // Nothing else answers: an unknown code, something that isn't a hash, a deleted plane
    lookup("frs_unknown").await.assert_status(404);
    app.get("/api/v1/planes/by-setup-code/not-a-hash").await.assert_status(404);
    app.get(format!("/api/v1/planes/by-setup-code/{}", sha(&second).to_uppercase())).await.assert_status(404);
    db::query!("UPDATE planes SET deleted_at = now()").update().await?;
    lookup(&second).await.assert_status(404);
    Ok(())
}
