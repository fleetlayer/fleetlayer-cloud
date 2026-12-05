//! A hosted plane's public addresses (sc-9997), as the cell provisioner reports them once the cell runs, from the
//! hostnames hosted infra publishes each cell at (`public` in the provisioner's settings).
//!
//! - `planes.hooks_url`: where services send the plane's webhooks (`https://…`); NULL until the cell runs, or when the
//!   provisioner publishes none. The plane card shows it.
//! - `planes.dashboard_url`: the cell's view-only dashboard; NULL likewise, and when its release runs no dashboard.
//!
//! Never the cell's internal addresses: those stay the provisioner's.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE planes
    ADD COLUMN hooks_url TEXT,
    ADD COLUMN dashboard_url TEXT;
"#;
