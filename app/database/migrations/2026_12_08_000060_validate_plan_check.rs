//! Checks the plan constraint the per-person plan's migration added `NOT VALID`, in a transaction of its own, so the
//! check doesn't block reads (sc-9579).

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE organizations VALIDATE CONSTRAINT organizations_plan_check;
"#;
