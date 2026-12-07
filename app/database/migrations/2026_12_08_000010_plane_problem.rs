//! What's wrong with a hosted plane, as the cells sync (`crate::cells::sync`) last saw it, for its card: `slow` (its
//! cell is taking longer than it should to be made or to start) or `lost` (the provisioner no longer has the cell of
//! a plane that ran). Null when nothing is.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE planes ADD COLUMN problem TEXT;
"#;
