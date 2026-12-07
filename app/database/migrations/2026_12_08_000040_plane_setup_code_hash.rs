//! The SHA-256 of a plane's latest setup code (sc-10896), never the code: `fleetlayer plane root init` asks the account
//! service which plane ID the cell holding its code reported (`crate::plane_setup::by_setup_code`), so a wrong or
//! impostor address is refused before a root is made there.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE planes ADD COLUMN setup_code_sha256 TEXT;
CREATE UNIQUE INDEX planes_setup_code_sha256 ON planes (setup_code_sha256);
"#;
