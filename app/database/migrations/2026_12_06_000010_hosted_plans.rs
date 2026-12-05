//! Hosted Fleetlayer's plans (sc-9503): Solo, Team and Company, a trial with no free plan, and the subscription's
//! state as Stripe's events report it.
//!
//! - `plan`: `none` until a subscription starts (it was `free`), then `solo`, `team` or `company`; `staff` stays.
//! - `trial_ends_at`: the trial's end, 14 days after the creator's sign-up (`crate::billing`). Organizations made
//!   before this get 14 days from now.
//! - `subscription_status`, `cancel_at_period_end`, `current_period_end`: from the subscription's last event, so the
//!   pages and `billing::standing` need no call to Stripe.
//!
//! The credit ledger's columns and tables (`credits_balance`, `auto_reload_packs`, `credit_transactions`,
//! `credit_overrides` and the rest) aren't used any more. They stay until production shows them empty, then a later
//! migration drops them.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
ALTER TABLE organizations DROP CONSTRAINT organizations_plan_check;
UPDATE organizations SET plan = 'none' WHERE plan = 'free';
ALTER TABLE organizations ALTER COLUMN plan SET DEFAULT 'none';
ALTER TABLE organizations ADD CONSTRAINT organizations_plan_check
    CHECK (plan IN ('none', 'solo', 'team', 'company', 'staff'));

ALTER TABLE organizations
    ADD COLUMN trial_ends_at TIMESTAMPTZ NOT NULL DEFAULT now() + interval '14 days',
    ADD COLUMN subscription_status TEXT,
    ADD COLUMN cancel_at_period_end BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN current_period_end TIMESTAMPTZ;

-- A Team subscription from before keeps working as Team.
UPDATE organizations SET subscription_status = 'active' WHERE stripe_subscription_id IS NOT NULL;
"#;
