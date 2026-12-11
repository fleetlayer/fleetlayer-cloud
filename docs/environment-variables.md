# Environment variables

<!-- Generated from app/src/config.rs: edit the settings there, then run app/'s tests with FLEETLAYER_GOLDEN_UPDATE=1. -->

The server reads its settings from environment variables. Its own all start with `FLEETLAYER_`; the framework's keep their own names. Set them for every process (`serve`, `queue:work`, `schedule:work` and `migrate`). `app/.env.example` lists the same variables as a file to fill in.

The server refuses to start when a required variable is missing or any variable has a value its type can't take, and lists every such problem at once. With `APP_ENV=production` the variables marked *required in production* are required too. At startup it logs the settings it runs with, secrets masked, and warns about each `FLEETLAYER_` variable it doesn't read, naming the closest one it knows: a typo, or a setting that was renamed.

A boolean takes `true` or `false` (or `1`/`0`, `yes`/`no`, `on`/`off`). An empty value, or `null`, is the same as not setting the variable.

## Hosts

Routing by hostname: one server answers for the app and the API, and each host serves only its own paths. Set all three, each its own host, or none: a server on one host serves everything there.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_SITE_URL` | string |  | The marketing site's address, for links back to it and the signed-in check its pages make. Example: `https://fleetlayer.ai`. |
| `FLEETLAYER_APP_URL` | string |  | The web app's address, also used for the links in emails (`http://localhost` when unset). Example: `https://app.fleetlayer.ai`. |
| `FLEETLAYER_API_URL` | string |  | The API's address: `/api/v1`, the webhooks and `/status`. Example: `https://api.fleetlayer.ai`. |

## Network and database

Behind a load balancer: which proxies' `X-Forwarded-For` to believe, and how the database pool behaves.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_TRUSTED_PROXIES` | comma-separated list | `10.0.0.0/8` | The proxies in front of the app whose `X-Forwarded-For` is believed, as addresses or CIDR ranges. Behind them, a request's address is the nearest one that isn't a trusted proxy. |
| `FLEETLAYER_DB_ACQUIRE_TIMEOUT` | integer | `5` | How long, in seconds, a request waits for a pooled database connection before it fails with a 503 and Retry-After, rather than hanging while the queue grows. |
| `FLEETLAYER_DB_APPLICATION_NAME` | string |  | The `application_name` of this process's database connections, in Postgres's metrics and `pg_stat_activity`, such as `fleetlayer-web` or `fleetlayer-worker`. Letters, digits, dashes and underscores, at most 63 characters; anything else is ignored. |

## Sign-ups

Whether new people can sign up.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_WAITLIST` | boolean |  | **Required in production.** `true` keeps sign-ups closed: someone new goes on the waitlist instead of getting an account. Production must set it either way, so a dropped setting never opens sign-ups by surprise; elsewhere they're open unless it's set. |
| `FLEETLAYER_BETA_ADMISSIONS_PER_PERSON` | integer | `10` | While sign-ups are closed, how many new accounts one person's organization invitations may admit. Only people who came in by a staff beta invitation, and staff, admit anyone; past this number, the people they invite wait on the waitlist for staff. Accounts that exist already accept invitations without a limit. |

## Development sign-in

Development and tests only.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_DEV_LOGIN` | boolean | `false` | Lets anyone sign in as anyone by email, for local work and CI's screenshots. Only where `APP_ENV` is `local` or `testing`: anywhere else the app refuses to start with it on. |

## Email

Email through Postmark's API. Without a token nothing is sent, and the outbox keeps the emails pending.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_POSTMARK_SERVER_TOKEN` | string |  | **Required in production.** Secret. The Postmark server's API token. |
| `FLEETLAYER_MAIL_FROM` | string | `Fleetlayer <support@fleetlayer.ai>` | Who emails come from. |
| `FLEETLAYER_MAIL_REPLY_TO` | string | `support@fleetlayer.ai` | Where replies go. |
| `FLEETLAYER_POSTMARK_API_URL` | string |  | Tests only: a stand-in for Postmark's API that the end-to-end tests read the emails from. Only where `APP_ENV` is `local` or `testing`: anywhere else the app refuses to start with it set, because every email, sign-in links included, would go there. Example: `http://127.0.0.1:5161/postmark`. |

## Team

The people running this Fleetlayer.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_TEAM_EMAIL` | string | `support@fleetlayer.ai` | Where new sign-ups and feedback are sent. |

## Payments

Payments through Stripe. Production refuses to start on a test key, which would take no real payments while granting real plans.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_STRIPE_SECRET_KEY` | string |  | Secret. Stripe's secret or restricted key: a live one (`sk_live_`, `rk_live_`) in production. Unset, the app runs without billing (as it does while only the waitlist is open). |
| `FLEETLAYER_STRIPE_WEBHOOK_SECRET` | string |  | Secret. The webhook's signing secret. Stripe's endpoint is `/webhooks/stripe` on the API host, made with the API version billing reads (`API_VERSION` in `app/src/billing/stripe.rs`): events in any other are refused, and `stripe:setup` checks it. |
| `FLEETLAYER_PAST_DUE_DAYS` | integer | `14` | Days a subscription whose payment failed (Stripe's `past_due`, while it retries) still counts as paid up, from the first failure. After that the organization counts as lapsed, as it does once Stripe stops retrying. |
| `FLEETLAYER_STRIPE_API_URL` | string |  | Tests only: a stand-in for Stripe's API that the end-to-end tests run (e2e/fakes). Only where `APP_ENV` is `local` or `testing`, and never with a live key: otherwise the app refuses to start with it set. Example: `http://127.0.0.1:5161/stripe/v1`. |

## Heartbeats

Each scheduled job pushes its result to a [Gatus](https://gatus.io) external endpoint, so a run that failed, or no run at all, alerts. Each pair is the endpoint's URL and its token; a job without a URL pushes nothing.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_EMAILS_HEARTBEAT_URL` | string |  | Email delivery (the worker, every five minutes). |
| `FLEETLAYER_EMAILS_HEARTBEAT_TOKEN` | string |  | Secret. Email delivery's token. |
| `FLEETLAYER_SIGNUPS_HEARTBEAT_URL` | string |  | Sign-up notices to the team. |
| `FLEETLAYER_SIGNUPS_HEARTBEAT_TOKEN` | string |  | Secret. Sign-up notices' token. |
| `FLEETLAYER_DEVICE_PRUNE_HEARTBEAT_URL` | string |  | Pruning expired device sign-ins. |
| `FLEETLAYER_DEVICE_PRUNE_HEARTBEAT_TOKEN` | string |  | Secret. Device sign-in pruning's token. |
| `FLEETLAYER_WAITLIST_PRUNE_HEARTBEAT_URL` | string |  | The waitlist's hourly prune: unconfirmed sign-ups after a week, and old rate-limit records. |
| `FLEETLAYER_WAITLIST_PRUNE_HEARTBEAT_TOKEN` | string |  | Secret. The waitlist prune's token. |
| `FLEETLAYER_CELLS_HEARTBEAT_URL` | string |  | Hosted planes' cells: asking the provisioner for each plane asked for, and following it until it runs (every minute). It fails while a plane waits too long. |
| `FLEETLAYER_CELLS_HEARTBEAT_TOKEN` | string |  | Secret. The cells job's token. |
| `FLEETLAYER_TRIAL_NOTICES_HEARTBEAT_URL` | string |  | The trial's emails (hourly): that it ends in three days, and that it's over. It fails when one that's due wasn't queued. |
| `FLEETLAYER_TRIAL_NOTICES_HEARTBEAT_TOKEN` | string |  | Secret. The trial emails' token. |
| `FLEETLAYER_PLANE_LAPSES_HEARTBEAT_URL` | string |  | Lapsed organizations' planes (hourly): the emails, suspending and resuming. It fails when a step that's due didn't happen (the provisioner refused or couldn't be reached, or an email wasn't queued). |
| `FLEETLAYER_PLANE_LAPSES_HEARTBEAT_TOKEN` | string |  | Secret. The plane lapses job's token. |
| `FLEETLAYER_SEATS_HEARTBEAT_URL` | string |  | The plan's seats (every minute): each subscription's quantity following its organization's member count. It fails when Stripe refused a change or couldn't be reached. |
| `FLEETLAYER_SEATS_HEARTBEAT_TOKEN` | string |  | Secret. The seats job's token. |

## Hosted planes

Hosted control planes (sc-9535), while they're built.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_ONBOARDING` | boolean | `false` | `true` lets an organization's admins ask for a hosted control plane: the app's getting-started page and its `/api/ui/orgs/{org}/planes` endpoints. Off, the page and the endpoints aren't there. |

## Cells

The cell provisioner (sc-9504, sc-9505), which starts each hosted plane's cell. The app sends it requests signed with an Ed25519 key it holds alone; the provisioner has only the public key. Unset, a plane asked for stays `requested`.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_CELLS_URL` | string |  | The provisioner's address, inside the cluster. Example: `http://provisioner.fleetlayer-cells.svc:7701`. |
| `FLEETLAYER_CELLS_KEY_ID` | string |  | The signing key's ID, which the provisioner looks its public key up by (`keyid` in `Fleetlayer-Signature`). Example: `fleetlayer-cloud-1`. |
| `FLEETLAYER_CELLS_SIGNING_KEY` | string |  | Secret. The Ed25519 signing key: its 32-byte seed, base64. |

## Support access windows

Support access windows (sc-10773): a staff member reads a plane's metadata only in a window an owner's device approved, asked for with a request they signed on their own machine (`crate::support_staff`).

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_SUPPORT_WINDOWS` | boolean | `false` | `true` lets staff relay a support window's signed ask and close to a plane through the cell provisioner, and see a plane's windows, in the staff console. Off, those endpoints aren't there. The plane and the provisioner have a setting of their own, also off unless set. Keep it off everywhere but staging until launch gate sc-10981 (approver keys only from the owner's device chain). |

## Error reports

Error reports to [Sentry](https://sentry.io): failed requests, failed jobs and tasks, and panics, scrubbed of personal data and secrets, at most one a minute of each kind (`app/src/reporting.rs`). Read at startup, before everything else; `sentry:test` sends a test event.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_SENTRY_DSN` | string |  | Secret. The Sentry project's DSN. Unset, nothing is sent. |

## Retention

How long each kind of record is kept, in days. Each is also stated in the privacy policy.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_RETAIN_EMAIL_BODY_DAYS` | integer | `30` | Days after an email went before its body and data (links, names, amounts) are cleared. The row stays, with its kind, recipient, subject and time, as the record that it was sent. A failed email keeps its body until staff retry or dismiss it, then this long from its dismissal. |
| `FLEETLAYER_RETAIN_EMAIL_DAYS` | integer | `365` | Days before the outbox's sent and failed rows are deleted. |
| `FLEETLAYER_RETAIN_ADMIN_AUDIT_DAYS` | integer | `1095` | Days staff actions (`admin_audit`, the security record) are kept. |
| `FLEETLAYER_RETAIN_SESSION_DAYS` | integer | `30` | Days after a sign-in session's last request before its row is deleted. Sessions end after `SESSION_LIFETIME` idle; Laravel collects them only on a share of requests. |
| `FLEETLAYER_RETAIN_FAILED_JOB_DAYS` | integer | `30` | Days jobs that failed every retry are kept (their payloads can hold addresses). |

## Terms

The published texts and their version.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_TERMS_VERSION` | string |  | The version people accept: a date (`2026-12-07`) or another label that changes whenever any of the three texts does. Unset, nobody is asked. Set it with the three addresses. Example: `2026-12-07`. |
| `FLEETLAYER_TERMS_URL` | string |  | The terms of service. Example: `https://fleetlayer.ai/terms`. |
| `FLEETLAYER_PRIVACY_URL` | string |  | The privacy policy. Example: `https://fleetlayer.ai/privacy`. |
| `FLEETLAYER_DPA_URL` | string |  | The data processing agreement. Example: `https://fleetlayer.ai/dpa`. |
| `FLEETLAYER_TERMS_CHANGES_URL` | string |  | What changed since earlier versions, shown to someone who accepted one. Example: `https://fleetlayer.ai/changelog`. |

## Waitlist

Who may post to `POST /waitlist/join` from another origin.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_WAITLIST_ORIGINS` | comma-separated list |  | The origins of the pages that post to `POST /waitlist/join` (fleetlayer.ai's homepage form), comma-separated, each a scheme and host with no path. Outside production one may end in `:*` for any port, for a dev server (`http://10.5.7.37:*`). In production each must be `https://` with a public host name: never `localhost` or a private network's address. Unset, no other origin may post. Example: `https://fleetlayer.ai`. |

## Laravel Rust

The framework reads these itself, under its own names.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `APP_ENV` | string | `production` | `production`, `local` or `testing`. The image sets `production`. |
| `APP_KEY` | string |  | **Required in production.** Secret. Laravel's encryption key for sessions and cookies: 32 random characters. A new key signs everyone out. |
| `APP_URL` | string |  | The server's address, for URLs the framework builds. On one host, the only address you set. Example: `https://fleetlayer.example.com`. |
| `APP_BASE_PATH` | string |  | Where the app's files are (`public/`, `storage/`). The image sets `/app`. |
| `SERVER_HOST` | string |  | The address the web server listens on. The image sets `0.0.0.0`. |
| `SERVER_PORT` | integer |  | The web server's port. The image sets `5150`. |
| `LOG_CHANNEL` | string |  | Where logs go. The image sets `stderr`. |
| `DATABASE_URL` | string |  | Secret. The Postgres URL, with its credentials. Example: `postgres://fleetlayer:secret@db:5432/fleetlayer`. |
| `DB_CONNECTION` | string | `pgsql` | `pgsql`. |
| `DB_MAX_CONNECTIONS` | integer | `10` | The most database connections each process holds. Keep the sum across processes within Postgres's limit. |
| `CACHE_STORE` | string |  | `database`: the cache in Postgres, shared by every process. |
| `SESSION_DRIVER` | string |  | `database`: sign-in sessions in Postgres, shared by every process. |
| `QUEUE_CONNECTION` | string |  | `database`: the job queue in Postgres, worked by `queue:work`. |
| `GITHUB_CLIENT_ID` | string |  | **Required in production.** The GitHub OAuth app's client ID, for signing in with GitHub. |
| `GITHUB_CLIENT_SECRET` | string |  | **Required in production.** Secret. The GitHub OAuth app's client secret. |
| `GOOGLE_CLIENT_ID` | string |  | The Google OAuth client's ID, for signing in with Google (callback `/auth/google/callback`). Without it and its secret, the sign-in page offers GitHub and the emailed link only. |
| `GOOGLE_CLIENT_SECRET` | string |  | Secret. The Google OAuth client's secret. |

## Development and tests

Never set these in production.

| Variable | Type | Default | Description |
| --- | --- | --- | --- |
| `FLEETLAYER_APP_TEST_DATABASE_URL` | string |  | The tests' Postgres (each test borrows a copy of it). Default: CI's, `postgres://fleetlayer:fleetlayer@127.0.0.1:55433/fleetlayer_app_test`. |
| `FLEETLAYER_EMAIL_SNAPSHOTS` | string |  | A folder the email tests write each email's HTML to, for review. |
| `FLEETLAYER_GOLDEN_UPDATE` | string |  | `1` makes the tests write their golden files (this page among them) instead of comparing. |
