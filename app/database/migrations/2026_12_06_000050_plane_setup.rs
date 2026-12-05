//! How far a hosted plane's owner has set it up (sc-9504), from the cell provisioner's answer at each sync
//! (`crate::cells`).
//!
//! - `planes.plane_id`: the plane's ID (`fp_` and 26 base32 letters) once its owner's app has set it up around their
//!   recovery key; NULL until then.
//! - `planes.waiting_for_owner`: the cell runs and waits for its owner's app with the setup code.
//! - `planes.has_root`: the owner has made the plane's root (its admins' keys), so the setup code is used up.
//! - `planes.setup_code_at`: when an admin last got a setup code, which limits them to one every 20 seconds per plane
//!   (each one rewrites the cell's secret).
//!
//! The setup code itself is never stored: the app asks the provisioner for a new one when an admin wants it, shows it
//! once and forgets it.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE planes
    ADD COLUMN plane_id TEXT,
    ADD COLUMN waiting_for_owner BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN has_root BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN setup_code_at TIMESTAMPTZ;
"#;
