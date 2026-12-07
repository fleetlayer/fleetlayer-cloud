//! Validates `users.admitted_by`'s foreign key (sc-10757), added NOT VALID in the migration before, in a transaction
//! of its own so the users table isn't locked while it's checked.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE users VALIDATE CONSTRAINT users_admitted_by_fkey;
"#;
