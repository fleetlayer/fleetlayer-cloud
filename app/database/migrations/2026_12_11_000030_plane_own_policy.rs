//! Whether a hosted plane has rules of its own (sc-11257), from the cell provisioner's `plane_policy` at each sync
//! (`crate::cells`): false while the plane runs on Fleetlayer's built-in rules, which the plane card says, asking
//! its owner to sign a first policy.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE planes ADD COLUMN own_policy BOOLEAN NOT NULL DEFAULT false;
"#;
