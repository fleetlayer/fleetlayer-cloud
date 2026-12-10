//! The cell provisioner's client (sc-9504): signed requests, and the sync that asks for each plane's cell and follows
//! it until it runs.

use app::cells::{Provisioner, summary, sync};
use app::config::Cells;
use app::testing::fixtures;
use base64::Engine as _;
use ed25519_dalek::{Signature, SigningKey, Verifier as _};
use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use sha2::{Digest as _, Sha256};

const SEED: [u8; 32] = [7; 32];

fn settings() -> Cells {
    Cells {
        url: Some("http://provisioner.test:7701/".into()),
        key_id: Some("cloud-1".into()),
        signing_key: Some(base64::engine::general_purpose::STANDARD.encode(SEED)),
    }
}

fn provisioner() -> Provisioner {
    Provisioner::from_settings(&settings()).expect("valid settings").expect("configured")
}

/// Whether `header` is a valid signature of a request with this method, path and body, to the provisioner's host.
fn verifies(header: &str, method: &str, path: &str, body: &[u8]) -> bool {
    let parts: std::collections::HashMap<&str, &str> = header.split(',').filter_map(|p| p.split_once('=')).collect();
    let (Some(t), Some(n), Some(sig)) = (parts.get("t"), parts.get("n"), parts.get("sig")) else { return false };
    let Ok(sig) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(sig) else { return false };
    let Ok(signature) = Signature::from_slice(&sig) else { return false };
    let message = format!("{t}\n{n}\n{method}\nprovisioner.test:7701\n{path}\n{}", hex::encode(Sha256::digest(body)));
    parts.get("keyid") == Some(&"cloud-1")
        && SigningKey::from_bytes(&SEED).verifying_key().verify(message.as_bytes(), &signature).is_ok()
}

#[test]
fn requests_are_signed_with_the_key_the_provisioner_knows() {
    let p = provisioner();
    let header = p.signature(1_700_000_000, "nonce1", "POST", "/v1/cells", br#"{"name":"acme"}"#);
    assert!(header.starts_with("keyid=cloud-1,t=1700000000,n=nonce1,sig="), "{header}");
    assert!(verifies(&header, "POST", "/v1/cells", br#"{"name":"acme"}"#));
    // Anything else changed doesn't verify: the body, the path, the method
    assert!(!verifies(&header, "POST", "/v1/cells", br#"{"name":"evil"}"#));
    assert!(!verifies(&header, "POST", "/v1/cells/acme", br#"{"name":"acme"}"#));
    assert!(!verifies(&header, "GET", "/v1/cells", br#"{"name":"acme"}"#));
    // Nor another nonce or time
    assert!(!verifies(&header.replace("n=nonce1", "n=nonce2"), "POST", "/v1/cells", br#"{"name":"acme"}"#));
    assert!(!verifies(&header.replace("t=1700000000", "t=1700000001"), "POST", "/v1/cells", br#"{"name":"acme"}"#));
    // The same request again carries another signature, with another nonce
    assert_ne!(header, p.signature(1_700_000_000, "nonce2", "POST", "/v1/cells", br#"{"name":"acme"}"#));
}

#[test]
fn the_heartbeat_gets_problems_short_enough_for_a_url() {
    let long = vec!["x".repeat(1_000); 50];
    let line = summary(&long);
    assert!(line.chars().count() <= 2_001, "{}", line.len());
    assert!(summary(&["one".into(), "two".into()]) == "one; two");
}

#[test]
fn settings_need_the_key_with_the_url() {
    assert!(Provisioner::from_settings(&Cells { url: None, key_id: None, signing_key: None }).expect("ok").is_none());
    let no_key = Cells { signing_key: None, ..settings() };
    assert!(Provisioner::from_settings(&no_key).is_err());
    let short = Cells { signing_key: Some(base64::engine::general_purpose::STANDARD.encode([1u8; 16])), ..settings() };
    assert!(Provisioner::from_settings(&Cells { url: Some("not an address".into()), ..settings() }).is_err());
    assert!(Provisioner::from_settings(&short).is_err());
    let no_id = Cells { key_id: Some(" ".into()), ..settings() };
    assert!(Provisioner::from_settings(&no_id).is_err());
}

async fn plane(name: &str) -> laravel::Result<String> {
    let org = fixtures::organization(name).await?;
    let org_id = org.id;
    Ok(db::query!(
        "INSERT INTO planes (pid, organization_id, name, region) VALUES (gen_random_uuid(), {org_id}, {name}, 'eu') \
         RETURNING pid::text"
    )
    .scalar()
    .await?
    .expect("a plane"))
}

async fn state(name: &str) -> laravel::Result<(String, Option<String>)> {
    let row =
        db::query!("SELECT state, address FROM planes WHERE name = {name}").select_one().await?.expect("the plane");
    Ok((row.try_get("state")?, row.try_get("address")?))
}

#[laravel::test]
async fn a_plane_is_asked_for_then_followed_until_it_runs(app: Application) -> laravel::Result<()> {
    let pid = plane("acme").await?;
    let fake =
        client::fake().with("provisioner.test:7701/v1/cells", json!({ "name": "acme", "state": "creating" })).with(
            "provisioner.test:7701/v1/cells/acme",
            client::sequence()
                .push(json!({ "name": "acme", "state": "creating", "address": null }))
                .push(json!({ "name": "acme", "state": "ready", "address": "control.cell-acme.svc:7600" })),
        );
    let p = provisioner();

    assert_eq!(sync(&p).await?, Vec::<String>::new());
    assert_eq!(state("acme").await?, ("creating".into(), None));
    fake.assert_sent(|r| {
        let body = String::from_utf8_lossy(r.body()).into_owned();
        r.method().as_str() == "POST"
            && r.url().ends_with("/v1/cells")
            && body.contains(&format!(r#""plane":"{pid}""#))
            && body.contains(r#""region":"eu""#)
            && r.header("fleetlayer-signature").is_some_and(|h| verifies(h, "POST", "/v1/cells", r.body()))
    });
    let sent: Option<bool> = db::query!("SELECT sent_at IS NOT NULL FROM planes WHERE name = 'acme'").scalar().await?;
    assert_eq!(sent, Some(true), "the name is the provisioner's from the first request");

    assert!(sync(&p).await?.is_empty());
    assert_eq!(state("acme").await?, ("creating".into(), None));
    assert!(sync(&p).await?.is_empty());
    assert_eq!(state("acme").await?, ("ready".into(), Some("control.cell-acme.svc:7600".into())));
    fake.assert_sent(|r| {
        r.method().as_str() == "GET"
            && r.header("fleetlayer-signature").is_some_and(|h| verifies(h, "GET", "/v1/cells/acme", b""))
    });
    let _ = app;
    Ok(())
}

#[laravel::test]
async fn problems_fail_the_heartbeat_and_a_lost_cell_is_asked_for_again(app: Application) -> laravel::Result<()> {
    plane("lost").await?;
    plane("broken").await?;
    plane("slow").await?;
    plane("refused").await?;
    plane("gone").await?;
    plane("odd").await?;
    plane("bad-address").await?;
    db::query!("UPDATE planes SET state = 'creating' WHERE name IN ('lost', 'broken', 'slow')").update().await?;
    db::query!("UPDATE planes SET state = 'ready' WHERE name IN ('gone', 'odd', 'bad-address')").update().await?;
    db::query!("UPDATE planes SET updated_at = now() - interval '45 minutes' WHERE name IN ('slow', 'refused')")
        .update()
        .await?;
    let fake = client::fake()
        .with("provisioner.test:7701/v1/cells/lost", client::response().status(404).json(json!({})))
        .with("provisioner.test:7701/v1/cells/broken", json!({ "name": "broken", "state": "failed" }))
        .with("provisioner.test:7701/v1/cells/slow", json!({ "name": "slow", "state": "creating" }))
        .with("provisioner.test:7701/v1/cells/gone", client::response().status(404).json(json!({})))
        .with("provisioner.test:7701/v1/cells/odd", json!({ "name": "other", "state": "ready" }))
        .with(
            "provisioner.test:7701/v1/cells/bad-address",
            json!({ "name": "bad-address", "state": "ready", "address": "evil.example/path?x" }),
        )
        .with(
            "provisioner.test:7701/v1/cells",
            client::sequence()
                .push(json!({ "name": "lost", "state": "creating" }))
                .push(client::response().status(409).json(json!({ "error": "taken" }))),
        );

    let problems = sync(&provisioner()).await?;
    let all = problems.join("\n");
    assert!(all.contains("plane broken's cell failed"), "{all}");
    assert!(all.contains("plane slow's cell has been starting for 45 minutes"), "{all}");
    assert!(all.contains("plane refused: the provisioner refused cell refused: HTTP 409"), "{all}");
    assert!(all.contains("plane refused has waited 45 minutes"), "{all}");
    assert!(!all.contains("lost:"), "{all}");
    // Lost after it ran: an alert, and never made again
    assert!(all.contains("plane gone: the provisioner has lost the cell (it was ready)"), "{all}");
    assert!(all.contains("answered about another cell than odd"), "{all}");
    assert!(all.contains("gave cell bad-address an address that isn't one"), "{all}");
    assert_eq!(state("bad-address").await?, ("ready".into(), None));
    assert!(
        !fake
            .sent()
            .iter()
            .any(|r| r.method().as_str() == "POST" && String::from_utf8_lossy(r.body()).contains("gone")),
        "a lost running cell isn't asked for again"
    );
    assert_eq!(state("broken").await?.0, "failed");
    assert_eq!(state("refused").await?.0, "requested");
    // The card's problem line: slow while making or starting takes too long, lost once a running cell is gone
    let problems: Vec<(String, Option<String>)> = db::query!("SELECT name, problem FROM planes ORDER BY name")
        .select()
        .await?
        .iter()
        .map(|r| Ok((r.try_get("name")?, r.try_get("problem")?)))
        .collect::<laravel::Result<_>>()?;
    let problem = |name: &str| problems.iter().find(|(n, _)| n == name).and_then(|(_, p)| p.clone());
    assert_eq!(problem("slow").as_deref(), Some("slow"));
    assert_eq!(problem("refused").as_deref(), Some("slow"));
    assert_eq!(problem("gone").as_deref(), Some("lost"));
    assert_eq!(problem("broken"), None, "failed says so itself");
    assert_eq!(problem("lost"), None, "asked for again while it started");
    fake.assert_sent(|r| {
        r.method().as_str() == "POST" && String::from_utf8_lossy(r.body()).contains(r#""name":"lost""#)
    });

    // A deleted plane isn't followed
    db::query!("UPDATE planes SET deleted_at = now()").update().await?;
    let sent = fake.sent().len();
    assert!(sync(&provisioner()).await?.is_empty());
    assert_eq!(fake.sent().len(), sent);
    let _ = app;
    Ok(())
}

#[laravel::test]
async fn how_far_the_owner_has_set_the_plane_up_is_recorded(app: Application) -> laravel::Result<()> {
    plane("acme").await?;
    db::query!("UPDATE planes SET state = 'ready', address = 'control.cell-acme.svc:7600'").update().await?;
    // A hosted plane's ID is a kit plane's (`fk_`, fleetlayer sc-10929); one set up by hand (`fp_`) is read too.
    let id = format!("fk_{}", "a".repeat(26));
    let other = format!("fp_{}", "b".repeat(26));
    let ready = |extra: serde_json::Value| {
        let mut body = json!({ "name": "acme", "state": "ready", "address": "control.cell-acme.svc:7600" });
        body.as_object_mut().expect("an object").extend(extra.as_object().expect("an object").clone());
        body
    };
    let _fake = client::fake().with(
        "provisioner.test:7701/v1/cells/acme",
        client::sequence()
            .push(ready(json!({ "plane_id": null, "waiting_for": "owner", "plane_root": false })))
            .push(ready(json!({ "plane_id": id, "waiting_for": null, "plane_root": true })))
            .push(ready(json!({ "plane_id": id, "waiting_for": null, "plane_root": true, "plane_policy": true })))
            .push(ready(json!({ "plane_id": other, "waiting_for": null, "plane_root": true })))
            .push(ready(json!({ "plane_id": "not-an-id", "plane_root": true }))),
    );
    let setup = || async {
        let row =
            db::query!("SELECT plane_id, waiting_for_owner, has_root, own_policy FROM planes WHERE name = 'acme'")
                .select_one()
                .await?
                .expect("the plane");
        Ok::<_, laravel::Error>((
            row.try_get::<Option<String>>("plane_id")?,
            row.try_get::<bool>("waiting_for_owner")?,
            row.try_get::<bool>("has_root")?,
            row.try_get::<bool>("own_policy")?,
        ))
    };
    let p = provisioner();

    assert!(sync(&p).await?.is_empty());
    assert_eq!(setup().await?, (None, true, false, false));
    assert!(sync(&p).await?.is_empty());
    assert_eq!(setup().await?, (Some(id.clone()), false, true, false));
    // The owner signed rules of their own (sc-11257)
    assert!(sync(&p).await?.is_empty());
    assert_eq!(setup().await?, (Some(id.clone()), false, true, true));
    // Another ID at the same address would be another plane: an alert, and the recorded one stays
    let problems = sync(&p).await?.join("\n");
    assert!(problems.contains("another plane ID than the one recorded"), "{problems}");
    assert_eq!(setup().await?.0, Some(id.clone()));
    let problems = sync(&p).await?.join("\n");
    assert!(problems.contains("a plane ID that isn't one"), "{problems}");
    assert_eq!(setup().await?.0, Some(id));
    let _ = app;
    Ok(())
}

#[laravel::test]
async fn the_cells_public_addresses_are_recorded_and_checked(app: Application) -> laravel::Result<()> {
    plane("acme").await?;
    db::query!("UPDATE planes SET state = 'ready', address = 'control.cell-acme.svc:7600'").update().await?;
    let ready = |api: serde_json::Value, hooks: serde_json::Value, dashboard: serde_json::Value| {
        json!({ "name": "acme", "state": "ready", "address": "control.cell-acme.svc:7600",
                "api_url": api, "hooks_url": hooks, "dashboard_url": dashboard })
    };
    let (api, hooks) = (json!("https://acme.cells.example"), json!("https://acme.hooks.cells.example"));
    let _fake = client::fake().with(
        "provisioner.test:7701/v1/cells/acme",
        client::sequence()
            .push(ready(api.clone(), hooks.clone(), json!("https://dash-acme.fleetlayer.cloud/")))
            .push(ready(api.clone(), json!("javascript:alert(1)"), json!(null)))
            .push(ready(api.clone(), json!("https://hooks-acme.fleetlayer.cloud/x\"<b>"), json!(null)))
            .push(ready(json!("http://acme.cells.example"), hooks.clone(), json!(null)))
            .push(ready(json!("https://ACME.cells.example"), hooks, json!(null)))
            .push(ready(json!(null), json!(null), json!(null))),
    );
    let urls = || async {
        let row = db::query!("SELECT api_url, hooks_url, dashboard_url FROM planes WHERE name = 'acme'")
            .select_one()
            .await?
            .expect("the plane");
        Ok::<_, laravel::Error>((
            row.try_get::<Option<String>>("api_url")?,
            row.try_get::<Option<String>>("hooks_url")?,
            row.try_get::<Option<String>>("dashboard_url")?,
        ))
    };
    let p = provisioner();
    assert!(sync(&p).await?.is_empty());
    let recorded = (
        Some("https://acme.cells.example".to_string()),
        Some("https://acme.hooks.cells.example".to_string()),
        Some("https://dash-acme.fleetlayer.cloud/".to_string()),
    );
    assert_eq!(urls().await?, recorded);
    // Anything but a plain https address is a problem, and what was recorded stays
    for field in ["hooks_url", "hooks_url", "api_url", "api_url"] {
        let problems = sync(&p).await?.join("\n");
        assert!(problems.contains(&format!("a {field} that isn't an https address")), "{problems}");
        assert_eq!(urls().await?, recorded);
    }
    // None published any more: cleared
    assert!(sync(&p).await?.is_empty());
    assert_eq!(urls().await?, (None, None, None));
    let _ = app;
    Ok(())
}

#[laravel::test]
async fn a_setup_code_is_asked_for_and_checked(app: Application) -> laravel::Result<()> {
    use app::cells::SetupCode;
    let code = format!("frs_{}", "a".repeat(32));
    // sc-10901: hosted cells' codes are marked, so the CLI knows them
    let hosted = format!("frs_h_{}", "b".repeat(32));
    let fake = client::fake()
        .with(
            "provisioner.test:7701/v1/cells/acme/setup-code",
            client::sequence()
                .push(json!({ "setup_code": code }))
                .push(json!({ "setup_code": hosted }))
                .push(client::response().status(409).json(json!({ "error": "set up" })))
                .push(json!({ "setup_code": "something else" })),
        )
        .with("provisioner.test:7701/v1/cells/gone/setup-code", client::response().status(404).json(json!({})));
    let p = provisioner();
    assert_eq!(p.setup_code("acme").await?, SetupCode::New(code));
    assert_eq!(p.setup_code("acme").await?, SetupCode::New(hosted));
    fake.assert_sent(|r| {
        r.method().as_str() == "POST"
            && r.header("fleetlayer-signature")
                .is_some_and(|h| verifies(h, "POST", "/v1/cells/acme/setup-code", r.body()))
    });
    assert_eq!(p.setup_code("acme").await?, SetupCode::SetUp);
    assert!(p.setup_code("acme").await.is_err(), "an answer that isn't a setup code");
    assert_eq!(p.setup_code("gone").await?, SetupCode::Unknown);
    let _ = app;
    Ok(())
}

#[laravel::test]
async fn the_cells_settings_are_read_from_the_whole_config(app: Application) -> laravel::Result<()> {
    // The sync job and the setup-code route read them there: `Cells` is no section of its own, and reading it as one
    // panicked
    let config = laravel::config();
    assert!(config.section::<app::config::Config>().cells.url.is_none());
    let _ = app;
    Ok(())
}

#[laravel::test]
async fn a_failed_cell_tells_the_admins_once_and_a_slow_one_clears(app: Application) -> laravel::Result<()> {
    plane("acme").await?;
    let ada = laravel::model::create!(app::models::User {
        pid: laravel::str::uuid7(),
        name: "Ada",
        email: "ada@example.com",
        staff: false
    })
    .await?;
    let acme = app::models::Organization::first_where(app::models::Organization::slug.eq("acme")).await?.unwrap();
    fixtures::member(&acme, &ada, "admin").await?;
    db::query!("UPDATE planes SET state = 'creating', updated_at = now() - interval '45 minutes'").update().await?;
    let _fake = client::fake().with(
        "provisioner.test:7701/v1/cells/acme",
        client::sequence()
            .push(json!({ "name": "acme", "state": "creating" }))
            .push(json!({ "name": "acme", "state": "failed" }))
            .push(json!({ "name": "acme", "state": "failed" })),
    );
    let p = provisioner();
    let problem = async || -> laravel::Result<Option<String>> {
        Ok(db::query!("SELECT problem FROM planes WHERE name = 'acme'").scalar::<Option<String>>().await?.flatten())
    };
    let told = async || -> laravel::Result<Option<i64>> {
        db::query!("SELECT count(*) FROM emails WHERE kind = 'plane_failed' AND recipient = 'ada@example.com'")
            .scalar()
            .await
    };
    sync(&p).await?;
    assert_eq!(problem().await?.as_deref(), Some("slow"));
    assert_eq!(told().await?, Some(0));
    sync(&p).await?;
    assert_eq!(problem().await?, None, "failed: the card says so itself");
    assert_eq!(told().await?, Some(1));
    sync(&p).await?;
    assert_eq!(told().await?, Some(1), "once per failure");
    let _ = app;
    Ok(())
}
