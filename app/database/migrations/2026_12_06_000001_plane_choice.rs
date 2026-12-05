//! An organization that runs its own control plane (sc-9535): `self_hosted_at` is set when an admin chooses
//! self-hosted on the getting-started page, which stops the app offering to set up a hosted one. Choosing hosted again
//! clears it.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
ALTER TABLE organizations ADD COLUMN self_hosted_at TIMESTAMPTZ;
"#;
