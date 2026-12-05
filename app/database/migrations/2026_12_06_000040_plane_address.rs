//! A plane's address in the cluster and its deletion (sc-9504).
//!
//! - `planes.address`: where the plane's cell answers inside the cluster, as the cell manager reports it once the
//!   cell runs; NULL until then. Customers reach the plane at `<name>.fleetlayer.cloud` through the ingress.
//! - `planes.state` gains `suspended`: the provisioner's word for a cell that's stopped with its volume and replica
//!   kept (`fleetlayer-cells suspend`).
//! - `planes.deleted_at`: when the plane was deleted (a device-signed request, once the gate's device chains exist).
//!   The row stays, as the record of what the organization had; its name is free again for anyone, so the name's
//!   uniqueness counts only planes that aren't deleted. A plane is its key, not its name (federation), so a name taken
//!   again later can't stand in for the old plane to its nodes.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
ALTER TABLE planes
    ADD COLUMN address TEXT,
    ADD COLUMN deleted_at TIMESTAMPTZ,
    DROP CONSTRAINT planes_name_key,
    DROP CONSTRAINT planes_state_check,
    ADD CONSTRAINT planes_state_check
        CHECK (state IN ('requested', 'creating', 'ready', 'failed', 'suspended'));
CREATE UNIQUE INDEX planes_name_live ON planes (name) WHERE deleted_at IS NULL;
"#;
