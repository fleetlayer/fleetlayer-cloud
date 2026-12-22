//! Dismiss the failed emails Postmark refused because their recipient is marked inactive (sc-13366). Delivery now
//! dismisses such an email as it fails, since no retry can deliver it; this does the same for the ones that failed
//! before. Postmark's refusal was stored as `Postmark: HTTP 422 ...: "You tried to send to recipient(s) that have been
//! marked as inactive ..."`. A 422 to an address at example.com, example.org or example.net counts too: those domains
//! are reserved and never receive mail. The rows stay, as failed and dismissed.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
SET LOCAL lock_timeout = '5s';
UPDATE emails SET dismissed_at = now(), updated_at = now()
WHERE state = 'failed' AND dismissed_at IS NULL AND last_error LIKE 'Postmark: HTTP 422%'
  AND (last_error ILIKE '%marked as inactive%' OR lower(recipient) ~ '@example\.(com|org|net)$');
"#;
