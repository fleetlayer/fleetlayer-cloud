//! Fleetlayer's configuration: every setting the server reads, in one typed struct ([`Config`]), read from
//! `FLEETLAYER_`-prefixed environment variables. The variables that Laravel Rust and the OAuth server read themselves keep
//! their own names and are described here too ([`schema`]), so the reference docs list everything one server needs.
//!
//! Each setting's doc comment, type, default, and whether it's required, required in production or secret are its
//! entry in the docs: `frontend/content/docs/self-hosting/environment-variables.md` and `app/.env.example` are
//! generated from them, and a test fails when either differs (`FLEETLAYER_GOLDEN_UPDATE=1` writes them).
//!
//! At boot ([`check`]) a missing or invalid setting, or one production needs, stops the app with every problem listed.
//! Then ([`report`]) the app logs what it runs with, secrets masked, and warns about each `FLEETLAYER_` variable nothing
//! reads, naming the closest one it knows.

use envschema::{Group, Settings, Variable};

/// The prefix of every Fleetlayer setting.
pub const PREFIX: &str = "FLEETLAYER_";

/// Every Fleetlayer setting. Each group is also a config section of its own (`Section<Storage>`, `Section<Stripe>`).
#[derive(Clone, Settings)]
pub struct Config {
    #[settings(nested)]
    pub hosts: HostUrls,
    #[settings(nested)]
    pub network: Network,
    #[settings(nested)]
    pub sign_ups: SignUps,
    #[settings(nested)]
    pub dev_login: DevLogin,
    #[settings(nested)]
    pub postmark: Postmark,
    #[settings(nested)]
    pub team: Team,
    #[settings(nested)]
    pub stripe: Stripe,
    #[settings(nested)]
    pub heartbeats: Heartbeats,
    #[settings(nested)]
    pub onboarding: Onboarding,
    #[settings(nested)]
    pub cells: Cells,
}

/// Routing by hostname: one server answers for the app and the API, and each host serves only its own paths. Set all
/// three, each its own host, or none: a server on one host serves everything there.
#[derive(Clone, Settings)]
#[settings(title = "Hosts")]
pub struct HostUrls {
    /// The marketing site's address, for links back to it and the signed-in check its pages make.
    #[env("FLEETLAYER_SITE_URL", example = "https://fleetlayer.ai")]
    pub site: Option<String>,
    /// The web app's address, also used for the links in emails (`http://localhost` when unset).
    #[env("FLEETLAYER_APP_URL", example = "https://app.fleetlayer.ai")]
    pub app: Option<String>,
    /// The API's address: `/api/v1`, the webhooks and `/status`.
    #[env("FLEETLAYER_API_URL", example = "https://api.fleetlayer.ai")]
    pub api: Option<String>,
}

/// Behind a load balancer: which proxies' `X-Forwarded-For` to believe, and how the database pool behaves.
#[derive(Clone, Settings)]
#[settings(title = "Network and database")]
pub struct Network {
    /// The proxies in front of the app whose `X-Forwarded-For` is believed, as addresses or CIDR ranges. Behind them,
    /// a request's address is the nearest one that isn't a trusted proxy.
    #[env("FLEETLAYER_TRUSTED_PROXIES", default = "10.0.0.0/8")]
    pub trusted_proxies: Vec<String>,
    /// How long, in seconds, a request waits for a pooled database connection before it fails with a 503 and
    /// Retry-After, rather than hanging while the queue grows.
    #[env("FLEETLAYER_DB_ACQUIRE_TIMEOUT", default = 5)]
    pub db_acquire_timeout: u64,
    /// The `application_name` of this process's database connections, in Postgres's metrics and
    /// `pg_stat_activity`, such as `fleetlayer-web` or `fleetlayer-worker`. Letters, digits, dashes and underscores, at
    /// most 63 characters; anything else is ignored.
    #[env("FLEETLAYER_DB_APPLICATION_NAME")]
    pub db_application_name: Option<String>,
}

/// Whether new people can sign up.
#[derive(Clone, Settings)]
#[settings(title = "Sign-ups")]
pub struct SignUps {
    /// `true` keeps sign-ups closed: someone new goes on the waitlist instead of getting an account. Production
    /// must set it either way, so a dropped setting never opens sign-ups by surprise; elsewhere they're open unless
    /// it's set.
    #[env("FLEETLAYER_WAITLIST", required_in_production)]
    pub waitlist: Option<bool>,
}

/// Development and tests only.
#[derive(Clone, Settings)]
#[settings(title = "Development sign-in")]
pub struct DevLogin {
    /// Lets anyone sign in as anyone by email, for local work and CI's screenshots. Only where `APP_ENV` is `local` or
    /// `testing`: anywhere else the app refuses to start with it on.
    #[env("FLEETLAYER_DEV_LOGIN", default = false)]
    pub enabled: bool,
}

/// Email through Postmark's API. Without a token nothing is sent, and the outbox keeps the emails pending.
#[derive(Clone, Settings)]
#[settings(title = "Email")]
pub struct Postmark {
    /// The Postmark server's API token.
    #[env("FLEETLAYER_POSTMARK_SERVER_TOKEN", secret, required_in_production)]
    pub token: Option<String>,
    /// Who emails come from.
    #[env("FLEETLAYER_MAIL_FROM", default = "Fleetlayer <support@fleetlayer.ai>")]
    pub from: String,
    /// Where replies go.
    #[env("FLEETLAYER_MAIL_REPLY_TO", default = "support@fleetlayer.ai")]
    pub reply_to: String,
}

/// The people running this Fleetlayer.
#[derive(Clone, Settings)]
#[settings(title = "Team")]
pub struct Team {
    /// Where new sign-ups and feedback are sent.
    #[env("FLEETLAYER_TEAM_EMAIL", default = "support@fleetlayer.ai")]
    pub email: String,
}

/// Payments through Stripe. Production refuses to start on a test key, which would take no real payments while
/// granting real plans.
#[derive(Clone, Settings)]
#[settings(title = "Payments")]
pub struct Stripe {
    /// Stripe's secret or restricted key: a live one (`sk_live_`, `rk_live_`) in production. Unset, the app runs
    /// without billing (as it does while only the waitlist is open).
    #[env("FLEETLAYER_STRIPE_SECRET_KEY", secret)]
    pub secret_key: Option<String>,
    /// The webhook's signing secret. Stripe's endpoint is `/webhooks/stripe` on the API host.
    #[env("FLEETLAYER_STRIPE_WEBHOOK_SECRET", secret)]
    pub webhook_secret: Option<String>,
}

/// Each scheduled job pushes its result to a [Gatus](https://gatus.io) external endpoint, so a run that failed, or no
/// run at all, alerts. Each pair is the endpoint's URL and its token; a job without a URL pushes nothing.
#[derive(Clone, Settings)]
#[settings(title = "Heartbeats")]
pub struct Heartbeats {
    /// Email delivery (the worker, every five minutes).
    #[env("FLEETLAYER_EMAILS_HEARTBEAT_URL")]
    pub emails_url: Option<String>,
    /// Email delivery's token.
    #[env("FLEETLAYER_EMAILS_HEARTBEAT_TOKEN", secret)]
    pub emails_token: Option<String>,
    /// Sign-up notices to the team.
    #[env("FLEETLAYER_SIGNUPS_HEARTBEAT_URL")]
    pub signups_url: Option<String>,
    /// Sign-up notices' token.
    #[env("FLEETLAYER_SIGNUPS_HEARTBEAT_TOKEN", secret)]
    pub signups_token: Option<String>,
    /// Pruning expired device sign-ins.
    #[env("FLEETLAYER_DEVICE_PRUNE_HEARTBEAT_URL")]
    pub device_prune_url: Option<String>,
    /// Device sign-in pruning's token.
    #[env("FLEETLAYER_DEVICE_PRUNE_HEARTBEAT_TOKEN", secret)]
    pub device_prune_token: Option<String>,
    /// The waitlist's hourly prune: unconfirmed sign-ups after a week, and old rate-limit records.
    #[env("FLEETLAYER_WAITLIST_PRUNE_HEARTBEAT_URL")]
    pub waitlist_prune_url: Option<String>,
    /// The waitlist prune's token.
    #[env("FLEETLAYER_WAITLIST_PRUNE_HEARTBEAT_TOKEN", secret)]
    pub waitlist_prune_token: Option<String>,
    /// Hosted planes' cells: asking the provisioner for each plane asked for, and following it until it runs (every
    /// minute). It fails while a plane waits too long.
    #[env("FLEETLAYER_CELLS_HEARTBEAT_URL")]
    pub cells_url: Option<String>,
    /// The cells job's token.
    #[env("FLEETLAYER_CELLS_HEARTBEAT_TOKEN", secret)]
    pub cells_token: Option<String>,
}

/// Hosted control planes (sc-9535), while they're built.
#[derive(Clone, Settings)]
#[settings(title = "Hosted planes")]
pub struct Onboarding {
    /// `true` lets an organization's admins ask for a hosted control plane: the app's getting-started page and its
    /// `/api/ui/orgs/{org}/planes` endpoints. Off, the page and the endpoints aren't there.
    #[env("FLEETLAYER_ONBOARDING", default = false)]
    pub enabled: bool,
}

/// The cell provisioner (sc-9504, sc-9505), which starts each hosted plane's cell. The app sends it requests signed
/// with an Ed25519 key it holds alone; the provisioner has only the public key. Unset, a plane asked for stays
/// `requested`.
#[derive(Clone, Settings)]
#[settings(title = "Cells")]
pub struct Cells {
    /// The provisioner's address, inside the cluster.
    #[env("FLEETLAYER_CELLS_URL", example = "http://provisioner.fleetlayer-cells.svc:7701")]
    pub url: Option<String>,
    /// The signing key's ID, which the provisioner looks its public key up by (`keyid` in `Fleetlayer-Signature`).
    #[env("FLEETLAYER_CELLS_KEY_ID", example = "fleetlayer-cloud-1")]
    pub key_id: Option<String>,
    /// The Ed25519 signing key: its 32-byte seed, base64.
    #[env("FLEETLAYER_CELLS_SIGNING_KEY", secret)]
    pub signing_key: Option<String>,
}

/// The variables Laravel Rust reads itself. Fleetlayer keeps the framework's names for them.
const FRAMEWORK: &[Variable] = &[
    Variable::new("APP_ENV", "`production`, `local` or `testing`. The image sets `production`.").default("production"),
    Variable::new(
        "APP_KEY",
        "Laravel's encryption key for sessions and cookies: 32 random characters. A new key signs everyone out.",
    )
    .secret()
    .required_in_production(),
    Variable::new(
        "APP_URL",
        "The server's address, for URLs the framework builds. On one host, the only address you set.",
    )
    .example("https://fleetlayer.example.com"),
    Variable::new("APP_BASE_PATH", "Where the app's files are (`public/`, `storage/`). The image sets `/app`."),
    Variable::new("SERVER_HOST", "The address the web server listens on. The image sets `0.0.0.0`."),
    Variable::new("SERVER_PORT", "The web server's port. The image sets `5150`.").kind("integer"),
    Variable::new("LOG_CHANNEL", "Where logs go. The image sets `stderr`."),
    Variable::new("DATABASE_URL", "The Postgres URL, with its credentials.")
        .secret()
        .example("postgres://fleetlayer:secret@db:5432/fleetlayer"),
    Variable::new("DB_CONNECTION", "`pgsql`.").default("pgsql"),
    Variable::new(
        "DB_MAX_CONNECTIONS",
        "The most database connections each process holds. Keep the sum across processes within Postgres's limit.",
    )
    .kind("integer")
    .default("10"),
    Variable::new("CACHE_STORE", "`database`: the cache in Postgres, shared by every process."),
    Variable::new("SESSION_DRIVER", "`database`: sign-in sessions in Postgres, shared by every process."),
    Variable::new("QUEUE_CONNECTION", "`database`: the job queue in Postgres, worked by `queue:work`."),
    Variable::new("GITHUB_CLIENT_ID", "The GitHub OAuth app's client ID, for signing in with GitHub.")
        .required_in_production(),
    Variable::new("GITHUB_CLIENT_SECRET", "The GitHub OAuth app's client secret.").secret().required_in_production(),
    Variable::new(
        "GOOGLE_CLIENT_ID",
        "The Google OAuth client's ID, for signing in with Google (callback `/auth/google/callback`). Without it and \
         its secret, the sign-in page offers GitHub and the emailed link only.",
    ),
    Variable::new("GOOGLE_CLIENT_SECRET", "The Google OAuth client's secret.").secret(),
];

/// Variables only development machines and the test suite read. Never set them in production.
const DEVELOPMENT: &[Variable] = &[
    Variable::new(
        "FLEETLAYER_APP_TEST_DATABASE_URL",
        "The tests' Postgres (each test borrows a copy of it). Default: CI's, \
         `postgres://fleetlayer:fleetlayer@127.0.0.1:55433/fleetlayer_app_test`.",
    ),
    Variable::new("FLEETLAYER_EMAIL_SNAPSHOTS", "A folder the email tests write each email's HTML to, for review."),
    Variable::new(
        "FLEETLAYER_GOLDEN_UPDATE",
        "`1` makes the tests write their golden files (this page among them) instead of comparing.",
    ),
];

/// `FLEETLAYER_` variables that other programs read (Fleetlayer's own CLI and node, in a developer's shell). The server
/// ignores them, so they get no warning.
pub const OTHER_PROGRAMS: &[&str] = &["FLEETLAYER_DEV_HOST", "FLEETLAYER_LEASE_KIND", "FLEETLAYER_ANALYTICS"];

/// Every variable the server reads or knows: its own settings, then the framework's and the ones only development and
/// tests use.
#[must_use]
pub fn schema() -> envschema::Schema {
    Config::schema()
        .with_group(Group::external(
            "Laravel Rust",
            "The framework reads these itself, under its own names.",
            FRAMEWORK,
        ))
        .with_group(Group::external("Development and tests", "Never set these in production.", DEVELOPMENT))
        .ignoring(OTHER_PROGRAMS)
}

/// Read every setting from Laravel's environment and set it: the whole [`Config`], and each group as a section of its
/// own. Each missing or invalid setting, and each one production needs and doesn't have, is kept for [`check`].
pub fn install(config: &mut laravel::config::Config, env: &laravel::config::Env) {
    let production = config.app.env.is_production();
    let source = |name: &str| env.get::<String>(name);
    let (settings, mut problems) = Config::load_reporting(&source, production);
    if production {
        problems.extend(schema().missing_in_production(&source));
    }

    tune_database(&mut config.database, &settings.network);
    config
        .set(Problems(problems))
        .set(settings.hosts.clone())
        .set(settings.network.clone())
        .set(settings.sign_ups.clone())
        .set(settings.dev_login.clone())
        .set(settings.postmark.clone())
        .set(settings.team.clone())
        .set(settings.stripe.clone())
        .set(settings.heartbeats.clone())
        .set(settings.onboarding.clone())
        .set(settings);
}

/// What [`install`] found wrong.
struct Problems(Vec<envschema::Problem>);

/// At boot, first: the app doesn't start with a required setting missing, a value its type can't take, or (in
/// production) a setting production needs unset. The error lists them all.
///
/// # Errors
/// Those problems.
pub fn check(config: &laravel::config::Config) -> laravel::Result<()> {
    match config.get::<Problems>() {
        Some(Problems(problems)) if !problems.is_empty() => {
            Err(laravel::Error::msg(envschema::Problems(problems.clone()).to_string()))
        }
        _ => Ok(()),
    }
}

/// At boot: log the settings the app runs with, secrets masked, and warn about each `FLEETLAYER_` variable in the
/// process's environment that nothing reads.
pub fn report(config: &laravel::config::Config) {
    if let Some(settings) = config.get::<Config>() {
        tracing::info!(settings = %settings.summary(), "Fleetlayer configuration");
    }
    warn_unknown(std::env::vars_os().filter_map(|(name, _)| name.into_string().ok()));
}

/// Warn about each `FLEETLAYER_` variable in `names` that nothing reads (a typo, or a renamed or removed setting),
/// naming the closest known one. Returns the warnings.
pub fn warn_unknown(names: impl IntoIterator<Item = String>) -> Vec<envschema::Unknown> {
    let names: Vec<String> = names.into_iter().collect();
    let unknown = schema().unknown(PREFIX, names.iter().map(String::as_str));
    for variable in &unknown {
        tracing::warn!(variable = %variable.name, closest = variable.closest.unwrap_or(""), "{variable}");
    }
    unknown
}

/// The reference page, `docs/environment-variables.md`.
#[must_use]
pub fn docs_page() -> String {
    format!(
        "# Environment variables\n\n<!-- Generated from app/src/config.rs: edit the settings there, then run app/'s \
         tests with FLEETLAYER_GOLDEN_UPDATE=1. -->\n\nThe server reads its settings from environment variables. Its \
         own all start with `FLEETLAYER_`; the framework's keep their own names. Set them for every process (`serve`, \
         `queue:work`, `schedule:work` and `migrate`). `app/.env.example` lists the same variables as a file to fill \
         in.\n\nThe server refuses to start when a required variable is missing or any variable has a value its type \
         can't take, and lists every such problem at once. With `APP_ENV=production` the variables marked *required \
         in production* are required too. At startup it logs the settings it runs with, secrets masked, and warns \
         about each `FLEETLAYER_` variable it doesn't read, naming the closest one it knows: a typo, or a setting that \
         was renamed.\n\nA boolean takes `true` or `false` (or `1`/`0`, `yes`/`no`, `on`/`off`). An empty value, or \
         `null`, is the same as not setting the variable.\n\n{}",
        schema().markdown()
    )
}

/// `app/.env.example`.
#[must_use]
pub fn dotenv_example() -> String {
    format!(
        "# Fleetlayer's hosted server: every environment variable it reads. Generated from app/src/config.rs (run app/'s \
         tests with\n# FLEETLAYER_GOLDEN_UPDATE=1); the reference is docs/environment-variables.md\n\n{}",
        schema().dotenv_example()
    )
}

/// A safe `application_name`: letters, digits, dashes and underscores, at most 63 characters; anything else is ignored.
fn application_name(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty() && name.len() <= 63 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .then(|| name.to_string())
}

/// The database connection's pool: a short wait for a pooled connection (`FLEETLAYER_DB_ACQUIRE_TIMEOUT`), so a burst of
/// CI builds that takes every connection answers 503 with Retry-After at once (`http::busy`) rather than holding each
/// request for the framework's default 30 seconds while the queue grows (today's server hung on 3 Dec 2026,
/// 16:02-16:07 UTC), and the processes' names in Postgres (`FLEETLAYER_DB_APPLICATION_NAME`).
fn tune_database(database: &mut laravel::config::database::Database, network: &Network) {
    let default = database.default.clone();
    let Some(connection) = database.connections.remove(&default) else { return };
    let seconds = i64::try_from(network.db_acquire_timeout).unwrap_or(5);
    let mut connection = connection.acquire_timeout(laravel::time::SignedDuration::from_secs(seconds));
    if let Some(name) = network.db_application_name.as_deref().and_then(application_name) {
        connection =
            connection.initialize(laravel::db::sqlx::AssertSqlSafe(format!("SET application_name = '{name}'")));
    }
    database.connections.insert(default, connection);
}

#[cfg(test)]
mod tests {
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
        let names =
            ["FLEETLAYER_POSTMARK_SERVER_TOKN", "FLEETLAYER_DEV_HOST", "FLEETLAYER_POSTMARK_SERVER_TOKEN", "PATH"];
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
        let files = [
            (root.join("../docs/environment-variables.md"), docs_page()),
            (root.join(".env.example"), dotenv_example()),
        ];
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
}
