# Incidents: Fleetlayer Cloud

How we handle a security, privacy or service incident in Fleetlayer Cloud: the account app here, the push relay, and
(once they run customers) the cells. It follows DocSpring's Incident Response Policy in Comp AI, the same company's
plan. DocSpring's Notion pages "Incident response and alerting" and "Privacy Request and Breach Runbook" give the
DocSpring side. If this page and the policy disagree, the policy wins and this page gets fixed.

Status: approved by Nathan on 8 Dec 2026 (sc-9532). The parts marked *not built* describe what the beta needs.

## What counts as an incident

Treat any of these as one, and if in doubt, record it:

- **The service is down or wrong for customers:**
  - app.fleetlayer.ai or api.fleetlayer.ai fails;
  - a cell fails, won't restore from its replica, or loses a node;
  - the push relay can't deliver.
- **One of our keys or tokens is exposed or used by someone it shouldn't be:**
  - the cells signing key (`FLEETLAYER_CELLS_SIGNING_KEY`);
  - the provisioner's R2 parent key;
  - the replica escrow keys;
  - the push relay's APNs key or Firebase account;
  - the release signing key;
  - Stripe, Postmark or GitHub OAuth secrets, `APP_KEY`;
  - Hetzner, Cloudflare or Backblaze tokens.
- **A cell reaches outside its own** namespace, Secrets, bucket prefix or network.
- **Signs the launch gate failed:**
  - a split view in the transparency log;
  - a witness that won't cosign;
  - a node's audit receipt that doesn't match;
  - anything suggesting the plane forged a message, approval or policy.
- **Abuse:**
  - phishing or malware on a page we host;
  - the relay used to spam phones;
  - one customer attacking another.
- **A customer, vendor or researcher reports a problem**, or a vendor holding our data reports a breach.
- **Personal data may have been seen by someone who shouldn't see it.**

## Who leads

- Nathan (CEO, privacy officer) leads. He decides whether a personal data breach has happened and who is told.
- The backup when he can't be reached is David, as for DocSpring, once he agrees to cover Fleetlayer (sc-9532,
  decision 12; asked 8 Dec 2026). Until he does, notices wait for Nathan.
- The session that owns fleetlayer-cloud is the on-call agent. It records and contains; it never tells a customer or
  an authority anything on its own.
- Reports from outside arrive at the security address (sc-10774). Until that exists, at hello@fleetlayer.ai.

## First steps

1. **Record it.** A Shortcut story on the Fleetlayer workflow with the `Incident` label. Use plane names, organization
   slugs and IDs, never people's data.
2. **Contain it.** Pick what fits:
   - **Stop new planes:** set `FLEETLAYER_ONBOARDING=false` and unset `FLEETLAYER_CELLS_URL`. Existing planes keep
     running, and the cells job stops asking the provisioner for anything.
   - **Stop one plane:** `fleetlayer-cells suspend <cell>`. It keeps the volume and the replica; `resume` starts it
     again.
   - **The cells signing key:**
     1. make a new key with `fleetlayer-cells new-request-key <file>`;
     2. add its public key to the provisioner's `keys:`, beside the old one;
     3. deploy the app with the new key;
     4. remove the old key from `keys:`.
   - **The provisioner's R2 parent key:** make a new one limited to the cells bucket, put it in the
     `fleetlayer-cells-provisioner` Secret, revoke the old one in Cloudflare. Cells get new credentials at their next
     renewal.
   - **The APNs key:** revoke it at Apple, put the new one in the relay's settings, then run `POST /v1/check`.
   - **App secrets** (Stripe, Postmark, GitHub, `APP_KEY`): rotate at the provider, then update the 1Password item
     the ExternalSecret reads. Tell `talira infra@agents-talira` first if the item's name changes. A new `APP_KEY`
     signs everyone out.
   - **A bad release:** `fleetlayer-cells rollback <cell> --yes` (it says first how much is lost), or roll the app
     back through talira-ai/infra.
3. **Assess the scope** from metadata:
   - the provisioner's append-only log (`/data/provisioner.jsonl`);
   - the cluster's audit log;
   - the account app's `admin_audit` table;
   - Sentry;
   - the R2 and Hetzner access logs.

   Sealed content (messages, events, audit entries, backups) can't be read by anyone holding only our keys. Say that to
   a customer only after checking that no customer key was involved.
4. **Fix the cause and recover.** A lost node: `fleetlayer-cells failover <cell> --to <node>`. A lost cell: restore
   from its replica, decrypted with the escrowed key (docs/cells.md in the public repo).
5. **Notify** where required (below).
6. **Review it.** A Notion incident record under Compliance, follow-up stories, and a blog idea if others would learn
   from it.

## Telling people

- **Customers whose data may be affected** (we're their processor): tell them without undue delay, and within 72
  hours of becoming aware, as the DPA promises.
  - Write to the organization's admins and billing owner.
  - Send it in phases. Don't wait for the investigation to finish.
  - Every notice says:
    - what happened;
    - what data and roughly how many people;
    - a contact;
    - the likely consequences;
    - what we're doing about it.
- **Our own data** (accounts, the waitlist, billing contacts): if the law requires it, tell the supervisory authority
  of each affected EU country within 72 hours. Our EU representative can route it. Tell the people affected without
  undue delay if the risk to them is high.
- **Service incidents:** the public status page (*not built*, sc-9513).

## Where alerts come from

- **Sentry**, project `docspring/fleetlayer-cloud-server`: failed requests, jobs and panics from the web, worker and
  scheduler. It reaches Fleetlayer's `errors` channel.
- **Gatus**:
  - `/status` on api.fleetlayer.ai;
  - `/up` and `/waitlist` on app.fleetlayer.ai;
  - each scheduled job's heartbeat (emails, signups, device_prune, waitlist_prune, cells);
  - the push relay's `/healthz` and its `/v1/check` every half hour.

  Gatus alerts to the infrastructure alerts room, where the triage agent forwards each alert to the session that owns
  the service.
- **The cells job's heartbeat** fails when the provisioner can't be reached, a cell failed or vanished under a live
  plane, or a plane waited too long. Treat a cell gone under a running plane as an incident: never ask for it again,
  since a new cell would be a new, empty plane.

## Records

Every incident gets a Shortcut story and a Notion incident record, whether or not anyone was notified. A security or
privacy incident's record says whether it was assessed as a personal data breach, and by whom. Records are kept for at
least 3 years.
