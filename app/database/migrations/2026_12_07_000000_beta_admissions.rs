//! Who admits whom into the closed beta (sc-10757).
//!
//! - `users.admitted_by`: the person whose organization invitation admitted this account while sign-ups were closed
//!   (NULL for staff's beta invitations, open sign-ups and accounts from before). Each person admits at most
//!   `FLEETLAYER_BETA_ADMISSIONS_PER_PERSON` accounts this way.
//! - `users.beta_admissions`: how many accounts this person's invitations have admitted or are admitting right now,
//!   raised before the new account is made and lowered if it isn't, so sign-ins at the same moment can't pass the
//!   limit.
//! - The foreign key is validated in the next migration, in a transaction of its own.
//! - `waitlist.invited_to`: the organization whose invitation someone signed in with, when it couldn't admit them
//!   (its sender over the limit, or not allowed to admit), so staff see why they're waiting.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
ALTER TABLE users ADD COLUMN admitted_by BIGINT;
ALTER TABLE users ADD CONSTRAINT users_admitted_by_fkey
    FOREIGN KEY (admitted_by) REFERENCES users(id) ON DELETE SET NULL NOT VALID;
ALTER TABLE users ADD COLUMN beta_admissions INTEGER NOT NULL DEFAULT 0;
ALTER TABLE waitlist ADD COLUMN invited_to TEXT;
"#;
