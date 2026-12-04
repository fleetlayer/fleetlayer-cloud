//! Fleetlayer's hosted service: its schema. From VisualCI's (Apache-2.0, changed: the visual testing tables are gone,
//! credits belong to organizations, and the waitlist is new).
//!
//! People and their sessions, the cache and the queue, sign-in identities and tokens come from the schema builder.
//! Everyone signs in with GitHub, whose accounts are in `identities`: no passwords, no "remember me" tokens.
//!
//! The rest is raw SQL: organizations and memberships, the credit ledger and its overrides, feedback, the emails
//! outbox, invitations, the CLI's device sign-in and the waitlist.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("users", |table| {
            table.id();
            table.uuid("pid").unique();
            table.string("name");
            table.string("email").unique();
            table.timestamp("email_verified_at").nullable();
            table.text("avatar_url").nullable();
            // The team's own: the staff pages
            table.boolean("staff").default(false);
            // How they signed up ("web", "console"), for the team's sign-up notice
            table.text("signup_via").nullable();
            table.timestamps();
            // Their email choices
            table.boolean("email_low_credits").default(true);
            table.boolean("email_receipts").default(true);
            // When the team got the sign-up notice: `timestamp with time zone`, which the schema builder can't make,
            // so SCHEMA changes its type
            table.timestamp("signup_notified_at").nullable();
            // "How did you hear about Fleetlayer?", asked once after sign-up
            table.boolean("heard_about_pending").default(false);
            table.text("heard_about_source").nullable();
            table.text("heard_about_detail").nullable();
        })
        .await?;

    tx.schema()
        .create("sessions", |table| {
            table.string("id").primary();
            // The signed-in user's pid: their auth id (`User::auth_id`)
            table.uuid("user_id").nullable().index();
            table.string("ip_address").length(45).nullable();
            table.text("user_agent").nullable();
            table.long_text("payload");
            table.timestamp("last_activity").index();
        })
        .await?;

    // The database cache store
    tx.schema()
        .create("cache", |table| {
            table.string("key").primary();
            table.medium_text("value");
            table.timestamp("expiration").index();
        })
        .await?;

    tx.schema()
        .create("cache_locks", |table| {
            table.string("key").primary();
            table.string("owner");
            table.timestamp("expiration").index();
        })
        .await?;

    // The database queue: jobs, failed jobs and job batches
    tx.schema()
        .create("jobs", |table| {
            table.id();
            table.string("queue").index();
            table.long_text("payload");
            table.integer("attempts").default(0);
            table.timestamp("reserved_at").nullable();
            table.timestamp("available_at");
            table.timestamp("created_at");
        })
        .await?;

    tx.schema()
        .create("failed_jobs", |table| {
            table.id();
            table.string("job_id").length(36).unique();
            table.string("connection");
            table.string("queue");
            table.long_text("payload");
            table.long_text("error");
            table.timestamp("failed_at");

            table.index(["connection", "queue", "failed_at"]);
        })
        .await?;

    tx.schema()
        .create("job_batches", |table| {
            table.string("id").length(36).primary();
            table.string("name").nullable();
            table.integer("total_jobs");
            table.integer("pending_jobs");
            table.integer("failed_jobs");
            table.long_text("options");
            table.timestamp("created_at");
            table.timestamp("cancelled_at").nullable();
            table.timestamp("finished_at").nullable();
        })
        .await?;

    tx.schema()
        .create("job_batch_jobs", |table| {
            table.string("batch_id").length(36);
            table.string("job_id").length(36);
            table.string("status").length(16);

            table.primary(["batch_id", "job_id"]);
        })
        .await?;

    tx.schema()
        .create("identities", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            // "github"; `site` is empty for github.com (a self-hosted provider's host otherwise)
            table.string("forge");
            table.string("site").default("");
            table.string("forge_user_id");
            table.string("login");
            table.timestamps();
            table.unique(["forge", "site", "forge_user_id"]);
        })
        .await?;

    // Personal access tokens (`flc_…`): whatever their user can do, in every organization they belong to
    tx.schema()
        .create("user_tokens", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("name");
            // SHA-256 of the token, hex; the token itself is shown once
            table.string("token_hash").unique();
            table.string("token_prefix");
            table.timestamp("last_used_at").nullable();
            table.timestamps();
        })
        .await?;

    tx.query(SCHEMA).unprepared().await?;
    Ok(())
}

const SCHEMA: &str = r#"
ALTER TABLE users ALTER COLUMN signup_notified_at TYPE timestamp with time zone;

CREATE TABLE admin_audit (
    id bigint NOT NULL,
    user_id bigint,
    client text,
    agent text,
    tool text NOT NULL,
    arguments jsonb DEFAULT '{}'::jsonb NOT NULL,
    reason text,
    ok boolean NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

CREATE SEQUENCE admin_audit_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE admin_audit_id_seq OWNED BY admin_audit.id;

CREATE TABLE credit_transactions (
    id bigint NOT NULL,
    organization_id bigint NOT NULL,
    amount bigint NOT NULL,
    balance_after bigint NOT NULL,
    kind text NOT NULL,
    reference text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT credit_transactions_kind_check CHECK ((kind = ANY (ARRAY['purchase'::text, 'grant'::text, 'usage'::text, 'refund'::text, 'adjustment'::text])))
);

CREATE SEQUENCE credit_transactions_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE credit_transactions_id_seq OWNED BY credit_transactions.id;

CREATE TABLE feedback (
    id bigint NOT NULL,
    pid uuid NOT NULL,
    user_id bigint,
    account text NOT NULL,
    title text NOT NULL,
    kind text NOT NULL,
    description text NOT NULL,
    impact text,
    task text,
    request_ids jsonb DEFAULT '[]'::jsonb NOT NULL,
    tool text,
    error text,
    suggestion text,
    category text,
    source text DEFAULT 'agent'::text NOT NULL,
    session text,
    agent jsonb,
    idempotency_key text,
    channel text NOT NULL,
    client text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    notified_at timestamp with time zone,
    handled_at timestamp with time zone,
    handled_by bigint,
    handled_note text
);

CREATE SEQUENCE feedback_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE feedback_id_seq OWNED BY feedback.id;

CREATE TABLE memberships (
    id bigint NOT NULL,
    organization_id bigint NOT NULL,
    user_id bigint NOT NULL,
    role text DEFAULT 'member'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    source text NOT NULL,
    CONSTRAINT memberships_role_check CHECK ((role = ANY (ARRAY['admin'::text, 'member'::text, 'read'::text]))),
    CONSTRAINT memberships_source_check CHECK ((source = ANY (ARRAY['created'::text, 'invite'::text, 'staff'::text])))
);

CREATE SEQUENCE memberships_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE memberships_id_seq OWNED BY memberships.id;

CREATE TABLE organizations (
    id bigint NOT NULL,
    pid uuid NOT NULL,
    slug text NOT NULL,
    name text NOT NULL,
    credits_balance bigint DEFAULT 0 NOT NULL,
    stripe_customer_id text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    plan text DEFAULT 'free'::text NOT NULL,
    stripe_subscription_id text,
    auto_reload_packs integer DEFAULT 4 NOT NULL,
    reload_started_at timestamp with time zone,
    billing_problem text,
    reloads_paused_at timestamp with time zone,
    billing_email text,
    stripe_event_at timestamp with time zone,
    CONSTRAINT organizations_auto_reload_packs_check CHECK (((auto_reload_packs >= 0) AND (auto_reload_packs <= 50))),
    CONSTRAINT organizations_plan_check CHECK ((plan = ANY (ARRAY['free'::text, 'team'::text, 'staff'::text])))
);

CREATE SEQUENCE organizations_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE organizations_id_seq OWNED BY organizations.id;

ALTER TABLE ONLY admin_audit ALTER COLUMN id SET DEFAULT nextval('admin_audit_id_seq'::regclass);

ALTER TABLE ONLY credit_transactions ALTER COLUMN id SET DEFAULT nextval('credit_transactions_id_seq'::regclass);

ALTER TABLE ONLY feedback ALTER COLUMN id SET DEFAULT nextval('feedback_id_seq'::regclass);

ALTER TABLE ONLY memberships ALTER COLUMN id SET DEFAULT nextval('memberships_id_seq'::regclass);

ALTER TABLE ONLY organizations ALTER COLUMN id SET DEFAULT nextval('organizations_id_seq'::regclass);

ALTER TABLE ONLY admin_audit
    ADD CONSTRAINT admin_audit_pkey PRIMARY KEY (id);

ALTER TABLE ONLY credit_transactions
    ADD CONSTRAINT credit_transactions_pkey PRIMARY KEY (id);

ALTER TABLE ONLY feedback
    ADD CONSTRAINT feedback_account_idempotency_key_key UNIQUE (account, idempotency_key);

ALTER TABLE ONLY feedback
    ADD CONSTRAINT feedback_pid_key UNIQUE (pid);

ALTER TABLE ONLY feedback
    ADD CONSTRAINT feedback_pkey PRIMARY KEY (id);

ALTER TABLE ONLY memberships
    ADD CONSTRAINT memberships_organization_id_user_id_key UNIQUE (organization_id, user_id);

ALTER TABLE ONLY memberships
    ADD CONSTRAINT memberships_pkey PRIMARY KEY (id);

ALTER TABLE ONLY organizations
    ADD CONSTRAINT organizations_pid_key UNIQUE (pid);

ALTER TABLE ONLY organizations
    ADD CONSTRAINT organizations_pkey PRIMARY KEY (id);

ALTER TABLE ONLY organizations
    ADD CONSTRAINT organizations_slug_key UNIQUE (slug);

CREATE INDEX admin_audit_created ON admin_audit USING btree (created_at DESC);

CREATE INDEX credit_transactions_org ON credit_transactions USING btree (organization_id, id DESC);

CREATE INDEX credit_transactions_org_created ON credit_transactions USING btree (organization_id, created_at);

CREATE UNIQUE INDEX credit_transactions_purchase_once ON credit_transactions USING btree (organization_id, reference) WHERE (kind = 'purchase'::text);

CREATE INDEX feedback_account_created ON feedback USING btree (account, created_at);

CREATE INDEX feedback_unnotified ON feedback USING btree (created_at) WHERE (notified_at IS NULL);

CREATE UNIQUE INDEX organizations_stripe_customer_id ON organizations USING btree (stripe_customer_id) WHERE (stripe_customer_id IS NOT NULL);

ALTER TABLE ONLY admin_audit
    ADD CONSTRAINT admin_audit_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE SET NULL;

ALTER TABLE ONLY credit_transactions
    ADD CONSTRAINT credit_transactions_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES organizations(id) ON DELETE CASCADE;

ALTER TABLE ONLY feedback
    ADD CONSTRAINT feedback_handled_by_fkey FOREIGN KEY (handled_by) REFERENCES users(id) ON DELETE SET NULL;

ALTER TABLE ONLY feedback
    ADD CONSTRAINT feedback_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE SET NULL;

ALTER TABLE ONLY memberships
    ADD CONSTRAINT memberships_organization_id_fkey FOREIGN KEY (organization_id) REFERENCES organizations(id) ON DELETE CASCADE;

ALTER TABLE ONLY memberships
    ADD CONSTRAINT memberships_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE;

-- The emails outbox.
CREATE TABLE emails (
    id BIGSERIAL PRIMARY KEY,
    kind TEXT NOT NULL,
    dedupe_key TEXT NOT NULL UNIQUE,
    organization_id BIGINT REFERENCES organizations(id) ON DELETE CASCADE,
    user_id BIGINT REFERENCES users(id) ON DELETE CASCADE,
    recipient TEXT NOT NULL,
    data JSONB NOT NULL,
    subject TEXT,
    text_body TEXT,
    html_body TEXT,
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'sent', 'failed')),
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    claimed_at TIMESTAMPTZ,
    sent_at TIMESTAMPTZ,
    dismissed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX emails_pending ON emails (created_at) WHERE state = 'pending';

CREATE INDEX emails_organization ON emails (organization_id, created_at);

CREATE INDEX emails_failed ON emails (id) WHERE state = 'failed' AND dismissed_at IS NULL;

-- People who haven't had the team's sign-up notice yet.
CREATE INDEX users_signup_unnotified ON users (id) WHERE signup_notified_at IS NULL;

-- Invitations to an organization, by email or by a login on a forge. `for_user_id` is the account it's for when one
-- existed when it was sent, so it shows on their side; it waits for them to accept.
CREATE TABLE invitations (
    id BIGSERIAL PRIMARY KEY,
    pid UUID NOT NULL UNIQUE,
    organization_id BIGINT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    email TEXT,
    forge TEXT,
    login TEXT,
    role TEXT NOT NULL CHECK (role IN ('admin', 'member', 'read')),
    invited_by BIGINT REFERENCES users(id) ON DELETE SET NULL,
    accepted_by BIGINT REFERENCES users(id) ON DELETE SET NULL,
    accepted_at TIMESTAMPTZ,
    for_user_id BIGINT REFERENCES users(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK ((email IS NOT NULL) <> (login IS NOT NULL)),
    CHECK ((login IS NULL) = (forge IS NULL))
);

CREATE UNIQUE INDEX invitations_pending_email ON invitations (organization_id, lower(email))
    WHERE accepted_at IS NULL AND email IS NOT NULL;

CREATE UNIQUE INDEX invitations_pending_login ON invitations (organization_id, forge, lower(login))
    WHERE accepted_at IS NULL AND login IS NOT NULL;

CREATE INDEX invitations_for_user ON invitations (for_user_id) WHERE accepted_at IS NULL;

-- A CLI's device-code sign-in: the device code is stored hashed; a code gives one token, once.
CREATE TABLE device_logins (
    id BIGSERIAL PRIMARY KEY,
    device_code_hash TEXT NOT NULL UNIQUE,
    user_code TEXT NOT NULL UNIQUE,
    -- What's asking, shown on the approval page: "fleetlayer CLI on ada-laptop".
    client_name TEXT NOT NULL,
    -- Who asked for it (behind the trusted proxies, the address they report), shown on the approval page and counted
    -- for the per-address limit.
    requester_ip TEXT,
    last_polled_at TIMESTAMPTZ,
    user_id BIGINT REFERENCES users(id) ON DELETE CASCADE,
    approved_at TIMESTAMPTZ,
    denied_at TIMESTAMPTZ,
    -- When the CLI collected its token.
    consumed_at TIMESTAMPTZ,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX device_logins_requester ON device_logins (requester_ip, created_at);

-- The users' row for their own organization.
ALTER TABLE users ADD COLUMN personal_organization_id BIGINT REFERENCES organizations(id) ON DELETE SET NULL;

-- The waitlist for the hosted service: an email address, confirmed by a link in an email (double opt-in), and what
-- the person told us. `token_hash` is the SHA-256 of the token in the email's links (confirm and leave); the token
-- itself is never stored. Leaving deletes the row. Unconfirmed rows are deleted after a week (`waitlist::prune`).
CREATE TABLE waitlist (
    id BIGSERIAL PRIMARY KEY,
    pid UUID NOT NULL UNIQUE,
    email TEXT NOT NULL CHECK (char_length(email) BETWEEN 3 AND 254),
    -- 'own' (their own agents) or 'team' (their team's), when they picked one.
    use_case TEXT CHECK (use_case IN ('own', 'team')),
    -- What they'd use it for, in their words.
    note TEXT CHECK (char_length(note) <= 1000),
    -- Their GitHub or X handle, as typed.
    handle TEXT CHECK (char_length(handle) <= 100),
    -- 'form', or 'github' when a GitHub sign-in put them here while sign-ups are closed.
    source TEXT NOT NULL DEFAULT 'form' CHECK (source IN ('form', 'github')),
    github_login TEXT,
    token_hash TEXT NOT NULL UNIQUE,
    confirmations_sent INTEGER NOT NULL DEFAULT 0,
    confirmation_sent_at TIMESTAMPTZ,
    confirmed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX waitlist_email ON waitlist (lower(email));
CREATE INDEX waitlist_unconfirmed ON waitlist (created_at) WHERE confirmed_at IS NULL;

-- Sign-up attempts per address, for the waitlist's rate limit: an HMAC of the address (never the address itself),
-- deleted after a day.
CREATE TABLE waitlist_attempts (
    id BIGSERIAL PRIMARY KEY,
    address_hash TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX waitlist_attempts_address ON waitlist_attempts (address_hash, created_at);

CREATE TABLE credit_overrides (
    organization_id BIGINT PRIMARY KEY REFERENCES organizations(id) ON DELETE CASCADE,
    -- The monthly allowance while it applies, in place of the plan's.
    credits BIGINT NOT NULL CHECK (credits > 0),
    -- The last day it applies (UTC).
    until DATE NOT NULL,
    label TEXT NOT NULL,
    reason TEXT NOT NULL,
    set_by BIGINT REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX credit_overrides_until ON credit_overrides (until);

CREATE TABLE credit_override_audit (
    id BIGSERIAL PRIMARY KEY,
    organization_id BIGINT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    user_id BIGINT REFERENCES users(id) ON DELETE SET NULL,
    -- Who: a staff member's email, or `console`.
    actor TEXT NOT NULL,
    old_allowance BIGINT NOT NULL,
    new_allowance BIGINT NOT NULL,
    -- The override set; all NULL when it was cleared.
    credits BIGINT,
    until DATE,
    label TEXT,
    reason TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX credit_override_audit_organization ON credit_override_audit (organization_id, created_at);
"#;
