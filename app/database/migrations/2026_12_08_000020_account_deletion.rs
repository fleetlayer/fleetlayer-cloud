//! A person deletes their own account (sc-10770): the row is emptied at once (`crate::auth::account_delete`) and
//! removed at `purge_at`, 30 days later, by the hourly prune (`crate::retention`).

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE users ADD COLUMN deleted_at TIMESTAMPTZ;
ALTER TABLE users ADD COLUMN purge_at TIMESTAMPTZ;
"#;
