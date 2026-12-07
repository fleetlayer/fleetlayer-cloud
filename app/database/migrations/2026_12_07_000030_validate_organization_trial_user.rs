//! Validates `organizations.created_by`'s and `trial_user_id`'s foreign keys (sc-10757), added NOT VALID in the
//! migration before, in a transaction of their own.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE organizations VALIDATE CONSTRAINT organizations_created_by_fkey;
ALTER TABLE organizations VALIDATE CONSTRAINT organizations_trial_user_id_fkey;
"#;
