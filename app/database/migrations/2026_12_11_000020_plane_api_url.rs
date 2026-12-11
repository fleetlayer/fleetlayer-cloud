//! A hosted plane's own public address (sc-10918), as the cell provisioner reports it once the cell runs:
//! `planes.api_url`, the HTTPS address nodes join with and the owner's apps connect to (`https://<name>.<zone>`). NULL
//! until the cell runs, and when the cluster serves it without TLS. The app shows and hands out this address, never one
//! built from the plane's name, so the zone lives only in the cells' settings.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE planes ADD COLUMN api_url TEXT;
"#;
