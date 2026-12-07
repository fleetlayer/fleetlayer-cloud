//! config.rs's unit tests, in a file of their own to keep config.rs under the length cap.

use std::io::Write;
use std::sync::{Arc, Mutex};

use super::*;

#[test]
fn an_application_name_is_used_only_when_it_is_safe() {
    assert_eq!(application_name(" fleetlayer-web ").as_deref(), Some("fleetlayer-web"));
    assert_eq!(application_name("fleetlayer_worker").as_deref(), Some("fleetlayer_worker"));
    assert_eq!(application_name(""), None);
    assert_eq!(application_name("web'; DROP TABLE x; --"), None);
    assert_eq!(application_name(&"a".repeat(64)), None);
}

#[test]
fn the_schema_has_no_mistakes() {
    assert_eq!(schema().mistakes(PREFIX), Vec::<String>::new());
}

/// Fleetlayer's CLI and node share the prefix: no server setting takes one of their names.
#[test]
fn no_setting_takes_another_programs_name() {
    let schema = schema();
    for name in OTHER_PROGRAMS {
        assert!(schema.variables().all(|v| v.name != *name), "{name} is another program's");
    }
}

#[test]
fn every_default_is_valid() {
    let (_, problems) = Config::load_reporting(&|_: &str| None, false);
    assert!(problems.iter().all(|p| !p.message.contains("default")), "{problems:?}");
}

/// A captured log, for asserting what was logged.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn captured(f: impl FnOnce()) -> String {
    let log = Captured::default();
    let writer = log.clone();
    let subscriber =
        tracing_subscriber::fmt().with_writer(move || writer.clone()).with_ansi(false).without_time().finish();
    tracing::subscriber::with_default(subscriber, f);
    String::from_utf8(log.0.lock().unwrap().clone()).unwrap()
}

#[test]
fn an_unknown_variable_is_warned_about_with_the_closest_known_one() {
    let names = ["FLEETLAYER_POSTMARK_SERVER_TOKN", "FLEETLAYER_DEV_HOST", "FLEETLAYER_POSTMARK_SERVER_TOKEN", "PATH"];
    let log = captured(|| {
        let unknown = warn_unknown(names.map(String::from));
        assert_eq!(unknown.len(), 1, "{unknown:?}");
    });
    assert!(log.contains("WARN"), "{log}");
    assert!(
        log.contains(
            "FLEETLAYER_POSTMARK_SERVER_TOKN is set, but nothing reads it (did you mean FLEETLAYER_POSTMARK_SERVER_TOKEN?)"
        ),
        "{log}"
    );
    assert!(!log.contains("FLEETLAYER_DEV_HOST"), "the CLI's: {log}");
}

#[test]
fn secrets_are_masked_when_the_configuration_is_logged() {
    let env = [
        ("FLEETLAYER_POSTMARK_SERVER_TOKEN", "postmark-secret-not-for-logs"),
        ("FLEETLAYER_MAIL_FROM", "Fleetlayer <test@example.com>"),
        ("FLEETLAYER_STRIPE_SECRET_KEY", "sk_live_secret-not-for-logs"),
        ("FLEETLAYER_EMAILS_HEARTBEAT_TOKEN", "heartbeat-secret-not-for-logs"),
    ];
    let settings = Config::load(&env, false).expect("valid");
    let summary = settings.summary().to_string();
    let debug = format!("{settings:?}");
    let log = captured(|| tracing::info!(settings = %settings.summary(), "Fleetlayer configuration"));
    for shown in [&summary, &debug, &log] {
        assert!(!shown.contains("not-for-logs"), "{shown}");
    }
    assert!(summary.contains(r#"FLEETLAYER_MAIL_FROM="Fleetlayer <test@example.com>""#), "{summary}");
    assert!(summary.contains("FLEETLAYER_POSTMARK_SERVER_TOKEN=<redacted>"), "{summary}");
}

/// The docs page and `.env.example` are generated from the schema: CI fails when they differ.
#[test]
fn the_generated_docs_match_the_schema() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let files =
        [(root.join("../docs/environment-variables.md"), docs_page()), (root.join(".env.example"), dotenv_example())];
    let update = std::env::var("FLEETLAYER_GOLDEN_UPDATE").is_ok_and(|v| v == "1");
    for (path, expected) in files {
        if update {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &expected).unwrap();
            continue;
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            committed == expected,
            "{} differs from app/src/config.rs's settings: run app/'s tests with FLEETLAYER_GOLDEN_UPDATE=1 and \
             commit it",
            path.display()
        );
    }
}
