//! A lapsed organization's hosted plane (sc-10756, Nathan's decision): its admins hear at once, it's suspended
//! `crate::billing::lapse::SUSPEND_DAYS` later, they hear again a week before its data is deleted, and paying resumes
//! it.
//!
//! - `organizations.lapsed_at`: when the lapse job first saw it lapsed with a plane, until it's in good standing again.
//! - `planes.unpaid_suspended_at`: when the app suspended the plane's cell for `unpaid`, until it resumed it.
//! - `planes.purge_at`: when the provisioner may delete the suspended cell's data, as it answered.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE organizations ADD COLUMN lapsed_at TIMESTAMPTZ;
ALTER TABLE planes ADD COLUMN unpaid_suspended_at TIMESTAMPTZ;
ALTER TABLE planes ADD COLUMN purge_at TIMESTAMPTZ;
"#;
