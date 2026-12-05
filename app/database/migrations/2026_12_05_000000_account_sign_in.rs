//! The account service's sign-in (sc-9501): invitations into the beta, sign-in links by email, and each
//! organization's billing owner.
//!
//! - `beta_invites`: staff invite an address (usually from the waitlist) while sign-ups are closed. The email's link
//!   carries a token whose SHA-256 is kept here; it's single-use and expires. A pending invitation also lets its
//!   address sign up directly, with Google, GitHub or a sign-in link. Signing up claims it first (`accepted_at`), so
//!   it makes one account; accepted ones are kept (who invited whom) with their token cleared; expired ones are deleted a week after they expire (`account::prune`).
//! - `email_logins`: a sign-in link sent by email, or a try that sent nothing (no address kept, only its HMAC). Only
//!   the token's SHA-256 is kept; a link works once, for 15 minutes, and rows go after a day. `address_hash` is the
//!   requester's network address as an HMAC (an IPv6 address by its /64), for the rate limits.
//! - `organizations.billing_owner_id`: the member who looks after the bill, set to each organization's first admin.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
CREATE TABLE beta_invites (
    id BIGSERIAL PRIMARY KEY,
    pid UUID NOT NULL UNIQUE,
    email TEXT NOT NULL CHECK (char_length(email) BETWEEN 3 AND 254),
    token_hash TEXT UNIQUE,
    invited_by BIGINT REFERENCES users(id) ON DELETE SET NULL,
    sends INTEGER NOT NULL DEFAULT 0,
    sent_at TIMESTAMPTZ,
    expires_at TIMESTAMPTZ NOT NULL,
    accepted_by BIGINT REFERENCES users(id) ON DELETE SET NULL,
    accepted_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX beta_invites_pending_email ON beta_invites (lower(email)) WHERE accepted_at IS NULL;
CREATE INDEX beta_invites_expires ON beta_invites (expires_at) WHERE accepted_at IS NULL;

CREATE TABLE email_logins (
    id BIGSERIAL PRIMARY KEY,
    -- The address a link went to; NULL for a try that sent nothing, which keeps only `email_hash`.
    email TEXT CHECK (char_length(email) BETWEEN 3 AND 254),
    -- An HMAC of the lowercased address, for the per-address limit, on every row.
    email_hash TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    address_hash TEXT NOT NULL,
    beta_invite_id BIGINT REFERENCES beta_invites(id) ON DELETE SET NULL,
    return_to TEXT CHECK (char_length(return_to) <= 4000),
    expires_at TIMESTAMPTZ NOT NULL,
    used_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX email_logins_email ON email_logins (email_hash, created_at);
CREATE INDEX email_logins_address ON email_logins (address_hash, created_at);

-- A Google sign-in while sign-ups are closed puts its verified address on the waitlist, as GitHub's does.
ALTER TABLE waitlist DROP CONSTRAINT waitlist_source_check;
ALTER TABLE waitlist ADD CONSTRAINT waitlist_source_check CHECK (source IN ('form', 'github', 'google'));

ALTER TABLE organizations ADD COLUMN billing_owner_id BIGINT REFERENCES users(id) ON DELETE SET NULL;
UPDATE organizations o SET billing_owner_id = (
    SELECT m.user_id FROM memberships m WHERE m.organization_id = o.id AND m.role = 'admin' ORDER BY m.id LIMIT 1
);
"#;
