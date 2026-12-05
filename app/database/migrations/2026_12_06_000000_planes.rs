//! Hosted control planes (sc-9535): an organization's request for a plane of its own, at `<name>.fleetlayer.cloud`.
//!
//! - `planes`: one row per plane an organization asked for. Onboarding (behind `FLEETLAYER_ONBOARDING`) only records
//!   the request (`requested`); the cell manager moves it on (`creating`, `ready`, `failed`). `name` is the plane's
//!   address, a DNS label, unique across every organization. The plane's address in the cluster and `deleted_at` come
//!   with the customer API (sc-9504), in a migration of their own.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
CREATE TABLE planes (
    id BIGSERIAL PRIMARY KEY,
    pid UUID NOT NULL UNIQUE,
    organization_id BIGINT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name TEXT NOT NULL UNIQUE CHECK (name ~ '^[a-z][a-z0-9-]{1,38}[a-z0-9]$' AND name NOT LIKE '%--%'),
    region TEXT NOT NULL CHECK (region IN ('eu')),
    state TEXT NOT NULL DEFAULT 'requested' CHECK (state IN ('requested', 'creating', 'ready', 'failed')),
    created_by BIGINT REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX planes_organization ON planes (organization_id);
"#;
