//! VisualCI's credits are gone (sc-9503 removed them from the code); this drops what they left in the schema
//! (sc-9596), after production showed it empty: the credit ledger, credit overrides and their audit, the
//! organizations' balance and automatic-reload columns, and the low-credits email preference.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
DROP TABLE IF EXISTS credit_override_audit;
DROP TABLE IF EXISTS credit_overrides;
DROP TABLE IF EXISTS credit_transactions;

ALTER TABLE organizations
    DROP COLUMN IF EXISTS credits_balance,
    DROP COLUMN IF EXISTS auto_reload_packs,
    DROP COLUMN IF EXISTS reload_started_at,
    DROP COLUMN IF EXISTS reloads_paused_at;

ALTER TABLE users DROP COLUMN IF EXISTS email_low_credits;
"#;
