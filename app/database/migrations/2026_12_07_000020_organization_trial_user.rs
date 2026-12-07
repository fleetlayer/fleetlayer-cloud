//! Whose organization it is and whose trial it shares, recorded on the organization itself (sc-10757), so removing
//! a membership changes neither.
//!
//! - `organizations.created_by`: who created it. The daily limit on new organizations counts these.
//! - `organizations.trial_user_id`: whose trial it shares. That's its creator, or, for a creator an organization's
//!   invitation admitted to the beta (`users.admitted_by`), whoever admitted them. One trial includes one hosted
//!   plane, across every organization that shares it.
//!
//! Filled in from each organization's 'created' membership, else (the trial only) from its billing owner. The foreign keys are validated in the next migration.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE organizations ADD COLUMN created_by BIGINT;
ALTER TABLE organizations ADD COLUMN trial_user_id BIGINT;
ALTER TABLE organizations ADD CONSTRAINT organizations_created_by_fkey
    FOREIGN KEY (created_by) REFERENCES users(id) ON DELETE SET NULL NOT VALID;
ALTER TABLE organizations ADD CONSTRAINT organizations_trial_user_id_fkey
    FOREIGN KEY (trial_user_id) REFERENCES users(id) ON DELETE SET NULL NOT VALID;
UPDATE organizations o SET created_by = u.id, trial_user_id = COALESCE(u.admitted_by, u.id)
    FROM memberships m JOIN users u ON u.id = m.user_id
    WHERE m.organization_id = o.id AND m.source = 'created';
UPDATE organizations o SET trial_user_id = COALESCE(u.admitted_by, u.id)
    FROM users u WHERE o.trial_user_id IS NULL AND u.id = o.billing_owner_id;
"#;
