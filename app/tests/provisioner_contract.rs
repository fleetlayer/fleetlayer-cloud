//! The cell provisioner's answers, by example (`tests/provisioner-contract/`, copied from the public Fleetlayer
//! repository by `scripts/refresh-provisioner-contract`, which records the commit in `SOURCE`). The provisioner's own
//! test builds each example from its code, so these are what it answers. Each one goes through the app's client: the
//! request the app sends must be the example's (method, path and body, signed), and what the app reads from the answer
//! must be what the example says. A new example is covered as it arrives; one the client can't send fails here.

use std::path::PathBuf;

use app::cells::{Cell, Provisioner, SetupCode, Suspension};
use app::config::Cells;
use base64::Engine as _;
use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::Value;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/provisioner-contract")
}

/// Every example, by file name, sorted.
fn examples() -> Vec<(String, Value)> {
    let mut all: Vec<(String, Value)> = std::fs::read_dir(dir())
        .expect("tests/provisioner-contract: run scripts/refresh-provisioner-contract")
        .map(|e| e.expect("a readable entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .map(|p| {
            let name = p.file_stem().expect("a file name").to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&p).expect("a readable example");
            (name, serde_json::from_str(&text).expect("an example is JSON"))
        })
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

fn provisioner() -> Provisioner {
    let cells = Cells {
        url: Some("http://provisioner.test:7701/".into()),
        key_id: Some("cloud-1".into()),
        signing_key: Some(base64::engine::general_purpose::STANDARD.encode([7u8; 32])),
    };
    Provisioner::from_settings(&cells).expect("valid settings").expect("configured")
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_string)
}

/// The cell the app should read from an answer's body.
fn cell(body: &Value) -> Cell {
    Cell {
        state: body["state"].as_str().expect("a state").to_string(),
        address: text(&body["address"]),
        plane_id: text(&body["plane_id"]),
        waiting_for_owner: body["waiting_for"] == "owner",
        has_root: body["plane_root"] == true,
        hooks_url: text(&body["hooks_url"]),
        dashboard_url: text(&body["dashboard_url"]),
    }
}

/// What the app made of one example's answer, and what the example says it should have, for the assertion.
async fn run(p: &Provisioner, request: &Value, status: u16, body: &Value) -> (String, String) {
    let ok = (200..300).contains(&status);
    let method = request["method"].as_str().expect("a method");
    let path = request["path"].as_str().expect("a path");
    let sent = &request["body"];
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match (method, segments.as_slice()) {
        ("POST", ["v1", "cells"]) => {
            let field = |k: &str| sent[k].as_str().expect("the create's fields").to_string();
            let got = p.create(&field("name"), &field("region"), &field("plane")).await;
            (format!("{:?}", got.ok()), format!("{:?}", ok.then(|| cell(body))))
        }
        ("GET", ["v1", "cells", name]) => {
            let got = p.status(name).await;
            let want = match status {
                404 => Some(None),
                _ if ok => Some(Some(cell(body))),
                _ => None,
            };
            (format!("{:?}", got.ok()), format!("{want:?}"))
        }
        ("POST", ["v1", "cells", name, verb @ ("suspend" | "resume")]) => {
            let got = p.suspension(name, *verb == "suspend", sent["reason"].as_str().expect("a reason")).await;
            let suspension = || Suspension {
                reasons: body["suspended_reasons"]
                    .as_array()
                    .expect("suspended_reasons")
                    .iter()
                    .map(|r| r.as_str().expect("a reason").to_string())
                    .collect(),
                purge_at: text(&body["purge_at"]),
            };
            let want = match status {
                404 => Some(None),
                _ if ok => Some(Some(suspension())),
                _ => None,
            };
            (format!("{:?}", got.ok()), format!("{want:?}"))
        }
        ("POST", ["v1", "cells", name, "setup-code"]) => {
            let got = p.setup_code(name).await;
            let want = match status {
                404 => Some(SetupCode::Unknown),
                409 => Some(SetupCode::SetUp),
                _ if ok => Some(SetupCode::New(body["setup_code"].as_str().expect("a setup code").to_string())),
                _ => None,
            };
            (format!("{:?}", got.ok()), format!("{want:?}"))
        }
        _ => panic!("the app's client has no call for {method} {path}: add one, or say why it doesn't need it"),
    }
}

#[laravel::test]
async fn the_apps_client_reads_every_answer_as_the_provisioner_gives_it(app: Application) -> laravel::Result<()> {
    let all = examples();
    assert!(all.len() >= 10, "only {} examples in {}", all.len(), dir().display());
    let p = provisioner();
    for (name, example) in &all {
        let request = &example["request"];
        let status = u16::try_from(example["status"].as_u64().expect("a status")).expect("an HTTP status");
        let path = request["path"].as_str().expect("a path");
        let fake = client::fake().with(
            &format!("provisioner.test:7701{path}"),
            client::response().status(status).json(example["body"].clone()),
        );
        let (got, want) = run(&p, request, status, &example["body"]).await;
        assert_eq!(got, want, "{name}: the app read the answer differently");

        let sent: Vec<_> = fake.sent().into_iter().collect();
        assert_eq!(sent.len(), 1, "{name}: one request");
        let r = &sent[0];
        assert_eq!(r.method().as_str(), request["method"], "{name}");
        assert!(r.url().ends_with(path), "{name}: sent to {}", r.url());
        assert!(r.header("fleetlayer-signature").is_some(), "{name}: signed");
        let body: Value = if r.body().is_empty() { Value::Null } else { serde_json::from_slice(r.body())? };
        assert_eq!(body, request["body"], "{name}: the body the app sends");
    }
    let _ = app;
    Ok(())
}

#[test]
fn the_examples_record_where_they_came_from() {
    let source =
        std::fs::read_to_string(dir().join("SOURCE")).expect("SOURCE: run scripts/refresh-provisioner-contract");
    assert!(source.starts_with("fleetlayer/fleetlayer@"), "{source}");
}
