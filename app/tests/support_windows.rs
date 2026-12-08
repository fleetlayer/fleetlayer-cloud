//! Support access windows in the staff console (sc-10773): staff relay an ask and a close they signed on their own
//! machine, see a plane's windows, and every ask and close is recorded in `admin_audit`. The provisioner is faked with
//! its own contract examples (`tests/provisioner-contract/`), so the signed requests here are the ones the plane checks.

use app::models::User;
use app::testing::fixtures;
use laravel::db;
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::Value;
use sha2::{Digest as _, Sha256};

/// The staff member the examples' certificate names.
const SAM: &str = "6f1c2d3e-5a4b-4c3d-8e2f-1a2b3c4d5e6f";
const PLANE_ID: &str = "fp_abcdefghijklmnopqrstuvwxyz";
const WINDOW: &str = "sw_7h3k5m2p4qx5c6v7b2n4m6k3ja";

/// The examples' "now" (2026-12-08T09:00:00Z): their certificate is good for 29 days from it.
const EXAMPLES_NOW: laravel::time::Timestamp = laravel::time::Timestamp::constant(1_796_720_400, 0);

fn with_windows() -> Application {
    app::testing::with_cells().with_env("FLEETLAYER_SUPPORT_WINDOWS", "true").create()
}

fn with_cells() -> Application {
    app::testing::with_cells().create()
}

fn example(name: &str) -> Value {
    let path = format!("{}/tests/provisioner-contract/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).expect("the example")).expect("JSON")
}

/// The provisioner answering with example `name`, at its own path.
fn answering(name: &str) -> client::HttpFake {
    let e = example(name);
    let path = e["request"]["path"].as_str().expect("a path");
    let status = u16::try_from(e["status"].as_u64().expect("a status")).expect("a status");
    client::fake()
        .with(&format!("provisioner.test:7701{path}"), client::response().status(status).json(e["body"].clone()))
}

/// What `fleetlayer support … --print` printed for example `name`, as text to paste.
fn printed(name: &str) -> String {
    example(name)["request"]["body"].to_string()
}

/// Sam (staff, the examples' certificate), Ada (staff too, another pid) and Bo (not staff); plane `acme`, set up and
/// sent. Returns the plane's pid.
async fn setting_up() -> laravel::Result<(User, User, User, String)> {
    let sam =
        create!(User { pid: laravel::str::Uuid::parse_str(SAM)?, name: "Sam", email: "sam@example.com", staff: true })
            .await?;
    let ada = create!(User { pid: laravel::str::uuid7(), name: "Ada", email: "ada@example.com", staff: true }).await?;
    let bo = create!(User { pid: laravel::str::uuid7(), name: "Bo", email: "bo@example.com", staff: false }).await?;
    let acme = fixtures::organization("acme").await?;
    let org_id = acme.id;
    let pid: String = db::query!(
        "INSERT INTO planes (pid, organization_id, name, region, state, plane_id, has_root, sent_at) \
         VALUES (gen_random_uuid(), {org_id}, 'acme', 'eu', 'ready', {PLANE_ID}, true, now()) RETURNING pid::text"
    )
    .scalar()
    .await?
    .expect("a plane");
    Ok((sam, ada, bo, pid))
}

/// The newest `admin_audit` row for `tool`: its arguments and whether it went through.
async fn audited(tool: &str) -> laravel::Result<Option<(Value, bool)>> {
    let row = db::query!("SELECT arguments, ok FROM admin_audit WHERE tool = {tool} ORDER BY id DESC LIMIT 1")
        .select_one()
        .await?;
    row.map(|r| Ok((r.try_get::<Value>("arguments")?, r.try_get::<bool>("ok")?))).transpose()
}

#[laravel::test(app = with_cells)]
async fn support_windows_are_off_unless_set(app: Application) -> laravel::Result<()> {
    let (sam, _, _, pid) = setting_up().await?;
    app.travel_to(EXAMPLES_NOW);
    let fake = client::fake();
    app.get("/api/ui/staff/planes").acting_as(&sam).await.assert_ok().assert_json_path("support_windows", false);
    app.get(format!("/api/ui/staff/planes/{pid}/support-windows")).acting_as(&sam).await.assert_status(404);
    app.post(format!("/api/ui/staff/planes/{pid}/support-windows"))
        .acting_as(&sam)
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "signed": printed("support-window-ask") }))
        .await
        .assert_status(404);
    assert!(fake.sent().is_empty(), "nothing reaches the provisioner");
    Ok(())
}

#[laravel::test(app = with_windows)]
async fn staff_relay_their_own_signed_ask_and_see_the_window(app: Application) -> laravel::Result<()> {
    let (sam, ada, bo, pid) = setting_up().await?;
    app.travel_to(EXAMPLES_NOW);
    let base = format!("/api/ui/staff/planes/{pid}/support-windows");
    let ask = |who: &User, signed: Value| {
        app.post(&base).acting_as(who).header("sec-fetch-site", "same-origin").json(json!({ "signed": signed }))
    };
    let list = answering("support-window-list");
    app.get("/api/ui/staff/planes").acting_as(&sam).await.assert_json_path("support_windows", true);
    app.get(&base).acting_as(&bo).await.assert_status(404);
    app.get(&base)
        .acting_as(&sam)
        .await
        .assert_ok()
        .assert_json_path("you", SAM)
        .assert_json_path("plane.plane_id", PLANE_ID)
        .assert_json_path("windows.0.state", "closed")
        .assert_json_path("windows.1.state", "denied");
    drop(list);

    let fake = answering("support-window-ask");
    // Not someone else's certificate, not another cell or plane, and only what the command printed
    ask(&ada, json!(printed("support-window-ask"))).await.assert_status(422);
    let mut other = example("support-window-ask")["request"]["body"].clone();
    other["ask"]["payload"]["cell"] = json!("other");
    ask(&sam, json!(other.to_string())).await.assert_status(422);
    other["ask"]["payload"]["cell"] = json!("acme");
    other["ask"]["payload"]["plane_id"] = json!(format!("fp_{}", "b".repeat(26)));
    ask(&sam, json!(other.to_string())).await.assert_status(422);
    let mut extra = example("support-window-ask")["request"]["body"].clone();
    extra["minutes"] = json!(60);
    ask(&sam, json!(extra.to_string())).await.assert_status(422);
    ask(&sam, json!("not json")).await.assert_status(422);
    ask(&sam, json!({ "certificate": {} })).await.assert_status(422);
    assert!(fake.sent().is_empty(), "nothing refused here reaches the provisioner");

    ask(&sam, json!(printed("support-window-ask")))
        .await
        .assert_ok()
        .assert_json_path("window.id", WINDOW)
        .assert_json_path("window.state", "waiting")
        .assert_json_path("window.decides", "an owner of the plane, in the Fleetlayer app on their phone");
    let sent = fake.sent();
    assert_eq!(sent.len(), 1);
    let body: Value = serde_json::from_slice(sent[0].body())?;
    assert_eq!(body, example("support-window-ask")["request"]["body"], "relayed unchanged");
    let (args, ok) = audited("support.ask").await?.expect("audited");
    assert!(ok);
    assert_eq!(args["answer"]["window"], WINDOW);
    assert_eq!(args["answer"]["ticket"], "sc-1234");
    assert!(args["answer"]["key_fingerprint"].as_str().is_some_and(|f| f.starts_with("SHA256:")), "{args}");
    assert_eq!(args["claimed"]["staff_name"], "Sam Lee");
    assert_eq!(args["claimed"]["reason"], "The owner asked why their second node won't link.");
    assert_eq!(args["nonce"], "q2Fz7Rk1Yb0cXv9WmLp3sA");
    assert_eq!(args["body_sha256"], hex::encode(Sha256::digest(sent[0].body())), "the hash of the bytes that went out");
    drop(fake);

    let open = answering("support-window-get-open");
    app.get(format!("{base}/{WINDOW}")).acting_as(&sam).await.assert_ok().assert_json_path("window.state", "open");
    app.get(format!("{base}/not-a-window")).acting_as(&sam).await.assert_status(404);
    // The old short shape, and digits outside base32, aren't window IDs: nothing is asked for them
    app.get(format!("{base}/sw_7h3k9m2p4q")).acting_as(&sam).await.assert_status(404);
    app.get(format!("{base}/sw_0h3k5m2p4qx5c6v7b2n4m6k3ja")).acting_as(&sam).await.assert_status(404);
    drop(open);
    Ok(())
}

#[laravel::test(app = with_windows)]
async fn a_refused_ask_says_why_and_is_recorded(app: Application) -> laravel::Result<()> {
    let (sam, _, _, pid) = setting_up().await?;
    app.travel_to(EXAMPLES_NOW);
    let ask = || {
        app.post(format!("/api/ui/staff/planes/{pid}/support-windows"))
            .acting_as(&sam)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "signed": printed("support-window-ask") }))
    };
    let busy = answering("error-support-window-busy");
    ask().await.assert_status(409);
    let (args, ok) = audited("support.ask").await?.expect("audited");
    assert!(!ok);
    assert_eq!(args["answer"]["named"]["window"], WINDOW, "the window already there");
    assert_eq!(args["answer"]["refused"]["status"], 409);
    drop(busy);

    let refused = answering("error-support-window-refused");
    let answer = ask().await;
    answer.assert_status(422);
    assert!(answer.text().contains("the certificate has run out"), "{}", answer.text());
    drop(refused);

    let off = answering("error-support-windows-off");
    ask().await.assert_status(409);
    drop(off);

    let down = client::fake()
        .with("provisioner.test:7701/v1/cells/acme/support-windows", client::response().status(502).json(json!({})));
    ask().await.assert_status(503);
    let (args, ok) = audited("support.ask").await?.expect("audited");
    assert!(!ok);
    assert!(args["answer"]["refused"]["error"].as_str().is_some_and(|e| e.contains("HTTP 502")), "{args}");
    drop(down);

    // A plane that isn't set up has nothing to read
    db::query!("UPDATE planes SET plane_id = NULL").update().await?;
    ask().await.assert_status(409);
    db::query!("UPDATE planes SET sent_at = NULL").update().await?;
    ask().await.assert_status(409);
    Ok(())
}

#[laravel::test(app = with_windows)]
async fn staff_close_a_window_signed_or_unsigned(app: Application) -> laravel::Result<()> {
    let (sam, _, _, pid) = setting_up().await?;
    app.travel_to(EXAMPLES_NOW);
    let close = |signed: Value| {
        app.post(format!("/api/ui/staff/planes/{pid}/support-windows/{WINDOW}/close"))
            .acting_as(&sam)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "signed": signed }))
    };
    let signed = answering("support-window-close");
    let mut other = example("support-window-close")["request"]["body"].clone();
    other["close"]["payload"]["window"] = json!("sw_aaaaaaaaaaaaaaaaaaaaaaaaab");
    close(json!(other.to_string())).await.assert_status(422);
    assert!(signed.sent().is_empty());
    close(json!(printed("support-window-close"))).await.assert_ok().assert_json_path("window.closed_by", "staff");
    let body: Value = serde_json::from_slice(signed.sent()[0].body())?;
    assert_eq!(body, example("support-window-close")["request"]["body"]);
    let (args, ok) = audited("support.close").await?.expect("audited");
    assert!(ok);
    assert_eq!(args["signed"], true);
    drop(signed);

    let unsigned = answering("support-window-close-unsigned");
    close(Value::Null).await.assert_ok().assert_json_path("window.closed_by", "unsigned");
    let body: Value = serde_json::from_slice(unsigned.sent()[0].body())?;
    assert_eq!(body, json!({}));
    let (args, _) = audited("support.close").await?.expect("audited");
    assert_eq!(args["signed"], false);
    assert_eq!(args["window"], WINDOW);
    drop(unsigned);

    let missing = answering("error-support-window-not-found");
    app.get(format!("/api/ui/staff/planes/{pid}/support-windows/sw_aaaaaaaaaaaaaaaaaaaaaaaaaa"))
        .acting_as(&sam)
        .await
        .assert_status(409);
    drop(missing);
    Ok(())
}

#[laravel::test(app = with_windows)]
async fn an_ask_the_plane_would_refuse_or_one_too_many_goes_nowhere(app: Application) -> laravel::Result<()> {
    let (sam, _, _, pid) = setting_up().await?;
    app.travel_to(EXAMPLES_NOW);
    let ask = |signed: Value| {
        app.post(format!("/api/ui/staff/planes/{pid}/support-windows"))
            .acting_as(&sam)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "signed": signed.to_string() }))
    };
    let fake = answering("support-window-ask");
    let body = || example("support-window-ask")["request"]["body"].clone();
    for (field, value) in [("minutes", json!(0)), ("minutes", json!(61)), ("ticket", json!(" ")), ("reason", json!(""))]
    {
        let mut bad = body();
        bad["ask"]["payload"][field] = value;
        ask(bad).await.assert_status(422);
    }
    let mut old = body();
    old["certificate"]["payload"]["not_after"] = json!(1_000_000_000);
    ask(old).await.assert_status(422);
    assert!(fake.sent().is_empty(), "none of those reaches the provisioner");
    assert!(audited("support.ask").await?.is_none(), "nor is recorded as relayed");

    let staff = sam.id;
    for _ in 0..app::support_staff::ASKS_PER_HOUR {
        db::query!(
            "INSERT INTO admin_audit (user_id, client, tool, arguments, ok) \
             VALUES ({staff}, 'web', 'support.ask', '{{}}'::jsonb, false)"
        )
        .insert()
        .await?;
    }
    ask(body()).await.assert_status(429);
    assert!(fake.sent().is_empty());
    db::query!("UPDATE admin_audit SET created_at = now() - interval '2 hours'").update().await?;
    ask(body()).await.assert_ok();
    Ok(())
}
