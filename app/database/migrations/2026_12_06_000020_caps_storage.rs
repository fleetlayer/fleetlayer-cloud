//! Spending caps and storage add-ons (sc-9503, design/hosted.md §7).
//!
//! - `organizations.monthly_cap_cents`: the most metered usage (hosted machines, snapshots, relay above its allowance)
//!   may cost in a calendar month (UTC), set by the billing owner or an admin; NULL is no cap. The account service
//!   enforces it itself (`billing::usage::charge`), before anything is used.
//! - `organizations.storage_packs`: storage add-ons on the subscription, each `billing::STORAGE_PACK` on top of the
//!   plan's own, as its Stripe subscription item's quantity says.
//! - `usage_charges`: each metered charge, once per organization (`reference` names what it's for and when), as the cap counts it.
//!   `reported_at` is when it went to Stripe's meter; nothing reports yet, the first metered item brings the reporter.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
ALTER TABLE organizations
    ADD COLUMN monthly_cap_cents BIGINT CHECK (monthly_cap_cents >= 0),
    ADD COLUMN storage_packs INTEGER NOT NULL DEFAULT 0 CHECK (storage_packs >= 0);

CREATE TABLE usage_charges (
    id BIGSERIAL PRIMARY KEY,
    organization_id BIGINT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    quantity NUMERIC NOT NULL CHECK (quantity >= 0),
    amount_cents BIGINT NOT NULL CHECK (amount_cents >= 0),
    reference TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    reported_at TIMESTAMPTZ,
    UNIQUE (organization_id, reference)
);
CREATE INDEX usage_charges_org_time ON usage_charges (organization_id, created_at);
"#;
