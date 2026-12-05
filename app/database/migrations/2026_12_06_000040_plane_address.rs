//! A plane's address in the cluster and its deletion (sc-9504).
//!
//! - `planes.address`: where the plane's cell answers inside the cluster, as the cell manager reports it once the
//!   cell runs; NULL until then. Customers reach the plane at `<name>.fleetlayer.cloud` through the ingress.
//! - `planes.state` gains `suspended`: the provisioner's word for a cell that's stopped with its volume and replica
//!   kept (`fleetlayer-cells suspend`).
//! - `planes.sent_at`: when the cell provisioner was first asked for the plane's cell (`crate::cells`), set just before
//!   the request goes. From then on the provisioner holds the name for that plane.
//! - `planes.deleted_at`: when the plane was deleted (a device-signed request, once the gate's device chains exist).
//!   The row stays, as the record of what the organization had. Its name is free again only if no cell was ever asked
//!   for (`sent_at` NULL): otherwise it stays held until a delete at the provisioner confirms the cell is gone (and
//!   clears `sent_at`), so a new plane can't be refused its name forever or meet the old plane's cell.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
ALTER TABLE planes
    ADD COLUMN address TEXT,
    ADD COLUMN sent_at TIMESTAMPTZ,
    ADD COLUMN deleted_at TIMESTAMPTZ,
    DROP CONSTRAINT planes_name_key,
    DROP CONSTRAINT planes_state_check,
    ADD CONSTRAINT planes_state_check
        CHECK (state IN ('requested', 'creating', 'ready', 'failed', 'suspended'));
CREATE UNIQUE INDEX planes_name_held ON planes (name) WHERE deleted_at IS NULL OR sent_at IS NOT NULL;
"#;
