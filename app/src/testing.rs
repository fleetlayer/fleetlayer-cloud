//! The application as tests run it.
//!
//! Each test borrows its own copy of the test database (`<name>_1`, `<name>_2`, …), built from the migrations, and
//! runs in a transaction that's rolled back. The database is `FLEETLAYER_APP_TEST_DATABASE_URL`, else CI's: on a shared
//! build machine, give each checkout its own name so agents' tests don't share copies.

use laravel::Application;
use laravel::foundation::ApplicationBuilder;

const CI_DATABASE: &str = "postgres://fleetlayer:fleetlayer@127.0.0.1:55433/fleetlayer_cloud_test";

pub fn create() -> Application {
    configure().create()
}

/// The test database: `FLEETLAYER_APP_TEST_DATABASE_URL`, else CI's.
#[must_use]
pub fn database_url() -> String {
    std::env::var("FLEETLAYER_APP_TEST_DATABASE_URL").unwrap_or_else(|_| CI_DATABASE.to_string())
}

pub fn configure() -> ApplicationBuilder {
    let url = database_url();
    crate::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("APP_DEBUG", "true"),
            ("BCRYPT_ROUNDS", "4"),
            ("BROADCAST_CONNECTION", "discard"),
            ("CACHE_STORE", "database"),
            ("FEATURE_STORE", "memory"),
            ("MAIL_MAILER", "log"),
            ("OTEL_SDK_DISABLED", "true"),
            // Production queues on the database and runs jobs on its worker; tests run them inline
            ("QUEUE_CONNECTION", "sync"),
            // Sessions and the cache in Postgres, as production keeps them
            ("SESSION_DRIVER", "database"),
            ("WORKFLOW_STORE", "memory"),
            ("DB_CONNECTION", "pgsql"),
            ("APP_URL", "https://app.fleetlayer.test"),
        ])
        .with_env("DATABASE_URL", url)
        .refresh_database()
}

/// [`configure`] with hosted planes on (`FLEETLAYER_ONBOARDING`) and a cell provisioner at `provisioner.test:7701`,
/// signing with the key whose seed is 32 sevens, for tests that fake it.
pub fn with_cells() -> ApplicationBuilder {
    use base64::Engine as _;
    configure()
        .with_env("FLEETLAYER_ONBOARDING", "true")
        .with_env("FLEETLAYER_CELLS_URL", "http://provisioner.test:7701")
        .with_env("FLEETLAYER_CELLS_KEY_ID", "cloud-1")
        .with_env("FLEETLAYER_CELLS_SIGNING_KEY", base64::engine::general_purpose::STANDARD.encode([7u8; 32]))
}

/// Rows most tests need: an organization and a member.
pub mod fixtures {
    use laravel::model::create;

    use crate::models::{Membership, Organization, User};

    /// Session values for a person who signed in `minutes_ago` (`TestRequest::with_session`): a delete needs a recent
    /// sign-in (`crate::auth::recent`).
    #[must_use]
    pub fn signed_in(minutes_ago: i64) -> serde_json::Value {
        let at = laravel::now().timestamp().as_second() - minutes_ago * 60;
        serde_json::json!({ crate::auth::recent::KEY: at })
    }

    /// # Errors
    /// On a database error.
    pub async fn organization(slug: &str) -> laravel::Result<Organization> {
        create!(Organization { pid: laravel::str::uuid7(), slug: slug, name: slug }).await
    }

    /// `role` is `admin`, `member` or `read`.
    ///
    /// # Errors
    /// On a database error.
    pub async fn member(organization: &Organization, user: &User, role: &str) -> laravel::Result<Membership> {
        create!(Membership { organization_id: organization.id, user_id: user.id, role: role, source: "created" }).await
    }

    /// A new user, named "Someone", who is a `role` member of the organization with id `organization_id`.
    ///
    /// # Errors
    /// On a database error.
    pub async fn user_in(organization_id: i64, email: &str, role: &str) -> laravel::Result<User> {
        let user = create!(User { pid: laravel::str::uuid7(), name: "Someone", email: email, staff: false }).await?;
        create!(Membership { organization_id: organization_id, user_id: user.id, role: role, source: "created" })
            .await?;
        Ok(user)
    }
}
