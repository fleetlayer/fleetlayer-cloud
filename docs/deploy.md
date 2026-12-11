# Deploying Fleetlayer cloud

From VisualCI's deploy notes (Apache-2.0), changed: one image, no renderer, storage or MCP.

Fleetlayer cloud runs on the products cluster (Hetzner k3s, managed in `talira-ai/infra`), in its own namespace
`fleetlayer-cloud`, following the cluster's per-product rules (infra's AGENTS.md): default-deny NetworkPolicies, its
own CloudNativePG cluster with its own R2 backups, secrets from 1Password through external-secrets.

CI (`.github/workflows/ci.yml`) builds `ghcr.io/fleetlayer/fleetlayer-cloud` (`docker/app.Dockerfile`) on every push
to main and, when the repository variable `DEPLOY_ENABLED` is `true`, commits its digest to `talira-ai/infra`
`k3s/resources/fleetlayer-cloud/kustomization.yaml` with the `INFRA_DEPLOY_KEY` secret (a write deploy key on
talira-ai/infra). The kustomization needs these lines for `scripts/ci/set_digests.py`:

```yaml
# fleetlayer-cloud commit: 0000000000000000000000000000000000000000
images:
  - name: ghcr.io/fleetlayer/fleetlayer-cloud
    digest: sha256:0000000000000000000000000000000000000000000000000000000000000000
```

The ghcr package is private: the namespace needs a pull secret.

## Workloads

| Workload | Image and command | Resources | Probes |
|---|---|---|---|
| web | `serve` (port 5150) | 100m / 256Mi | readiness and liveness `GET /up` |
| worker | `queue:work` | 100m / 256Mi | none over HTTP; `/status` covers it |
| scheduler | `schedule:work`: the scheduled tasks, each with its own heartbeat | 100m / 256Mi | the heartbeats |
| migrate | `migrate --force`, an ArgoCD Sync hook Job | | |
| postgres | CloudNativePG, 1 instance, Postgres 17, 5Gi, WAL and base backups to R2 | 250m / 512Mi | |

The pods' root filesystem can be read-only with an emptyDir at `/app/storage`.

## Environment

Every variable is in [environment-variables.md](environment-variables.md). For production:

| Variable | Value |
|---|---|
| `DATABASE_URL` | the CNPG app login; `FLEETLAYER_DB_APPLICATION_NAME` and `DB_MAX_CONNECTIONS` per workload |
| `DB_CONNECTION`, `CACHE_STORE`, `SESSION_DRIVER`, `QUEUE_CONNECTION` | `pgsql`, then `database` for the rest |
| `APP_KEY` | random, generated in the cluster (it also keys the waitlist's rate-limit hashes) |
| `APP_URL`, `FLEETLAYER_SITE_URL`, `FLEETLAYER_APP_URL`, `FLEETLAYER_API_URL` | `https://app.fleetlayer.ai`, then `https://fleetlayer.ai`, `https://app.fleetlayer.ai`, `https://api.fleetlayer.ai` |
| `FLEETLAYER_WAITLIST` | `true` (sign-ups closed; production refuses to boot without it set) |
| `FLEETLAYER_TRUSTED_PROXIES` | the cluster's pod networks |
| `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET` | the Fleetlayer cloud GitHub OAuth app; callback `https://app.fleetlayer.ai/auth/github/callback` (required in production) |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | the Fleetlayer cloud Google OAuth client (web application); redirect URI `https://app.fleetlayer.ai/auth/google/callback`. Optional: without them the sign-in page offers GitHub and the emailed link |
| `FLEETLAYER_POSTMARK_SERVER_TOKEN` | the Postmark server's token (required in production) |
| `FLEETLAYER_MAIL_FROM`, `FLEETLAYER_MAIL_REPLY_TO`, `FLEETLAYER_TEAM_EMAIL` | `Fleetlayer <hello@fleetlayer.ai>`, the support address, the team's address for sign-up notices |
| `FLEETLAYER_STRIPE_SECRET_KEY`, `FLEETLAYER_STRIPE_WEBHOOK_SECRET` | leave unset while only the waitlist runs |
| `FLEETLAYER_<NAME>_HEARTBEAT_URL`, `_TOKEN` | the Gatus external endpoints (Monitoring, below) |
| `FLEETLAYER_SENTRY_DSN` | the `docspring/fleetlayer-cloud-server` Sentry project's DSN, for the web, worker and scheduler (Monitoring, below) |

## Network

- Ingress: the products cluster's Cloudflare tunnel → Contour → web:5150, for `app.fleetlayer.ai` and
  `api.fleetlayer.ai`. fleetlayer.ai itself stays the public site; the app only links back to it.
- Email: Postmark, sending domain `fleetlayer.ai` (DKIM and Return-Path DNS records).
- web egress: Postgres, api.github.com and github.com, oauth2.googleapis.com (Google sign-in), api.postmarkapp.com,
  api.stripe.com.
- worker and scheduler egress: Postgres, api.postmarkapp.com, the Gatus heartbeats.
- web, worker and scheduler egress: Sentry's ingest host (the DSN's), for error reports.

## Monitoring

- Gatus on `https://api.fleetlayer.ai/status`: `[STATUS] == 200`, `[BODY].oldest_job_seconds < 900`,
  `[BODY].jobs_failed == 0`, `[BODY].oldest_pending_email_seconds < 1800` and `[BODY].emails_failed == 0`; on
  `https://app.fleetlayer.ai/up` and `https://app.fleetlayer.ai/waitlist`: `[STATUS] == 200`.
- The CNPG backup heartbeat, as Talira's.
- The scheduled tasks' heartbeats, each a Gatus external endpoint that alerts on a failed run and on a run that
  doesn't come: `EMAILS` (every minute), `SIGNUPS` (every minute), `WAITLIST_PRUNE` (hourly), `DEVICE_PRUNE` (daily).
- What's deployed: `curl -s https://api.fleetlayer.ai/status` gives the app's `commit`.
- Errors: Sentry project `docspring/fleetlayer-cloud-server` (`FLEETLAYER_SENTRY_DSN`, `app/src/reporting.rs`) gets
  every failed request, failed job or task and panic, scrubbed of personal data and secrets, one a minute of each
  kind per process, tagged with the environment and the release (the commit). Its events reach Fleetlayer's
  `errors` channel; the session that owns fleetlayer-cloud subscribes with `fleetlayer subscribe errors --subject
  fleetlayer-cloud-server`. After a deploy that changes reporting, `fleetlayer-cloud sentry:test` in a web pod sends
  a test event and prints its ID.

## Commands

Run in a web pod (`fleetlayer-cloud <command>`), each safe to run again (`app/src/console/staff.rs`):

- `user:create --email <address> --name <name> [--staff]`: make a verified account while sign-ups are closed (staff
  for the waitlist pages). They then sign in with GitHub or Google, matched by their verified address. A staff
  account is linked by address only for its first sign-in: after that, a sign-in through another GitHub or Google
  account with the same address is refused (403), so link the one they'll use first, or sign in by emailed link.
- `user:set-staff --email <address> --staff <true|false>`.
- `org:add-member --org <slug> --user <email or GitHub login> [--role admin|member|read]`.
- `org:set-plan --org <slug> --plan <staff|none>`: DocSpring's own organizations; the other plans come only from a
  Stripe subscription.
- `org:delete --org <slug>`: an organization with no subscription or invoices.
- `stripe:setup`: the Stripe products, each plan's monthly price and the portal, once Stripe is configured. It then checks the webhook endpoint for `/webhooks/stripe` sends its events in the API version billing reads (`API_VERSION` in `app/src/billing/stripe.rs`), and says how to make it again when it doesn't: Stripe can't change an endpoint's version.

## Runbooks

- [Incidents](runbooks/incidents.md): what counts, who leads, containing it, telling customers.
- [Support access](runbooks/support-access.md): what staff and agents may see, and when.
- [Deleting customers' data](runbooks/data-deletion.md): what a customer can delete, and the steps.
