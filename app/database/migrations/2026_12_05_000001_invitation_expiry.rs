//! Invitations to an organization expire (sc-9501 follow-up): members bring teammates into the beta through them, so
//! an invitation is single-use and lasts 7 days. Its organization's admins can send it again, which starts a fresh 7
//! days (`sends` counts the emails, so each one is a new message); staff see the open ones and can revoke them. Ones
//! nobody accepted are deleted a week after they expire, with their emails.
//!
//! Invitations still pending when this runs get 7 days from now.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
ALTER TABLE invitations ADD COLUMN expires_at TIMESTAMPTZ;
UPDATE invitations SET expires_at = CASE WHEN accepted_at IS NULL THEN now() ELSE created_at END + interval '7 days';
ALTER TABLE invitations ALTER COLUMN expires_at SET NOT NULL, ALTER COLUMN expires_at SET DEFAULT now() + interval '7 days';
ALTER TABLE invitations ADD COLUMN sends INTEGER NOT NULL DEFAULT 1;
CREATE INDEX invitations_expires ON invitations (expires_at) WHERE accepted_at IS NULL;
"#;
