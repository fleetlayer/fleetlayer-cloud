//! One per-person plan (sc-9579, Nathan's decision of 8 Dec 2026): `cloud` replaces the placeholder Solo, Team and
//! Company plans.
//!
//! - `plan` may be `cloud`. `solo`, `team` and `company` stay allowed while the release before this one still serves
//!   (expand, then contract); a later migration drops them. The constraint is checked in the next migration, in its
//!   own transaction. Organizations on them move to `cloud`: production had none
//!   (checked read-only on 8 Dec 2026), so this maps only development and staging data.
//! - `seats`: the plan item's quantity on the subscription, as Stripe's last event said, while it's on `cloud`'s price
//!   (`crate::billing::seats` keeps it equal to the member count).
//! - `discount_percent`, `discount_ends_at`: the subscription's discount (the beta's coupon) as its last event said,
//!   so the page shows what Stripe bills.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE organizations DROP CONSTRAINT organizations_plan_check;
ALTER TABLE organizations ADD CONSTRAINT organizations_plan_check
    CHECK (plan IN ('none', 'cloud', 'solo', 'team', 'company', 'staff')) NOT VALID;
ALTER TABLE organizations
    ADD COLUMN seats INTEGER,
    ADD COLUMN discount_percent DOUBLE PRECISION,
    ADD COLUMN discount_ends_at TIMESTAMPTZ;
UPDATE organizations SET plan = 'cloud' WHERE plan IN ('solo', 'team', 'company');
"#;
