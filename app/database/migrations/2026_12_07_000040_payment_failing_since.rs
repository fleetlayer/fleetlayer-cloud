//! When an organization's subscription payment started failing (sc-10760): `past_due` counts as paid up only for
//! `FLEETLAYER_PAST_DUE_DAYS` from then. Organizations past due already start counting now.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE organizations ADD COLUMN payment_failing_since TIMESTAMPTZ;
UPDATE organizations SET payment_failing_since = now() WHERE subscription_status IN ('past_due', 'unpaid');
"#;
