# Fleetlayer cloud: design

Fleetlayer cloud is the hosted side of Fleetlayer. What hosted Fleetlayer becomes is still being decided; what's
decided is a hosted control plane and managed machines for agents, with Fleetlayer itself staying open source. Until
then this app runs one thing in production: the waitlist.

It began as a copy of VisualCI (Apache-2.0, see NOTICE). VisualCI's visual testing was removed; its starter kit
stays, so accounts, organizations and billing are ready when hosted Fleetlayer needs them.

## Stack

- `app/`: a Laravel Rust app (the `laravel` crate, 0.1.x). One binary, `fleetlayer-cloud`, runs every process:
  `serve` (the web server), `queue:work`, `schedule:work` and `migrate`.
- Postgres for everything: data, the cache, sessions and the job queue.
- `frontend/`: a React app (Vite, TanStack Router and Query) for signed-in pages. Its build is the image's
  `public/`; the server's Content-Security-Policy allows the scripts in its `index.html` by hash.
- Settings come from the environment, declared in `app/src/config.rs` with `envschema`. A missing or invalid
  setting stops the app at boot with every problem listed. `docs/environment-variables.md` is generated from it.
- Email goes through an outbox table (`emails`) that a scheduled job sends through Postmark every minute.

## Hosts

Production sets three hosts, or none (a single-host install serves everything on any host):

| Host | Serves |
|---|---|
| `fleetlayer.ai` (`FLEETLAYER_SITE_URL`) | nothing here: the marketing site is the public Fleetlayer repo's Astro site |
| `app.fleetlayer.ai` (`FLEETLAYER_APP_URL`) | the waitlist pages, sign-in, the React app, `/staff/waitlist.csv`, `/.well-known/security.txt` |
| `api.fleetlayer.ai` (`FLEETLAYER_API_URL`) | `/api/v1/*`, the Stripe webhook, `/status` |

Only `/up` answers an unknown host. Nothing builds a URL from the Host header.

## The waitlist (`app/src/waitlist.rs`)

The app host's `/` shows a signed-out visitor the form; a signed-in person gets the React app. fleetlayer.ai's
"Join the waitlist" section links to it, optionally with `?email=…&for=own|team&handle=…` to fill it in.

1. The form asks for an email address, and optionally who it's for (my own agents or my team's), what they'd use it
   for (free text, up to 1,000 characters) and a GitHub or X handle. It says what we keep and why.
2. `POST /waitlist` checks the CSRF token (or a same-origin `Sec-Fetch-Site`), the honeypot field `website` (filled
   in: the same answer, nothing kept) and the rate limit: 5 joins per address per 10 minutes and 20 per day, keyed
   on an HMAC of the client address (behind the trusted proxies, the right-most untrusted `X-Forwarded-For`
   entry). The address is lowercased and checked.
3. One SQL statement adds the row, or updates an unconfirmed one with the same address, so two joins at once make
   one row. A confirmed address is never changed by a join: anyone can type anyone's address. A confirmation is
   sent when the row is new, or unconfirmed with fewer than 3 sent and none in the last 10 minutes; each send
   replaces the token, so only the newest link works. Tokens are stored hashed.
4. The confirmation email has two links: confirm, and leave. Each opens a page with one button that posts the
   token back, because mail scanners follow links.
5. Leaving deletes the row and every waitlist email sent to the address.
6. The hourly prune (`schedule:work`) deletes addresses nobody confirmed within 7 days and their emails, rate-limit
   records after a day, and the links in sent confirmations an hour after they went. It pushes the
   `waitlist_prune` heartbeat.
7. With sign-ups closed (`FLEETLAYER_WAITLIST=true`, required to be set in production), someone new who signs in
   with GitHub or Google and isn't invited (below) goes on the waitlist, confirmed with the provider's verified
   address, and gets no account. People with an account sign in as usual. Staff accounts are made with
   `user:create --email … --name … --staff`.

### Joining in one step from fleetlayer.ai (`app/src/waitlist_join.rs`)

fleetlayer.ai's homepage form posts straight to `POST /waitlist/join` on the app host: `{email, audience:
"own"|"team"|null, website}` as JSON from its script, or the same fields as an ordinary form post without one.

- Every well-formed address gets a 202, whether it's new, waiting or confirmed, so the answer never says who's on
  the list. A waiting address gets its confirmation (step 3 above). A confirmed one gets a short "you're already on
  the list" email (`waitlist_already`) with fresh links, which replace the old ones; it counts against the same
  limit as a confirmation (3 emails to an address in all, 10 minutes apart). A filled honeypot is a 202 with nothing
  kept. A malformed address is a 422 and too many tries a 429 (the same per-network limit), each with a `message`.
  A form post gets a 303 back to the page instead: `?waitlist=sent|invalid|busy#waitlist`.
- CORS answers only the origins in `FLEETLAYER_WAITLIST_ORIGINS`, with no credentials; production allows only public
  `https://` origins. A request from another origin is a 403. The route is outside the `web` group: a page on
  another site can't hold a CSRF token, and this way no session or cookie is made for it. Double opt-in and the rate
  limits are its protection: nothing joins until the address's owner confirms.
- The survey (who it's for, how they run their agents, a handle) is on the confirmed page, posted to
  `POST /waitlist/about` with the link's token and saved against the confirmed row, filled in with what the row
  holds. Who it's for (`for`, saved to `use_case`) is there in case the homepage stops asking: no choice leaves the
  `audience` the homepage sent, and a choice replaces it. The app's own form (`/`, with `?email=` to fill it in) works
  as before.

Staff see the list at `/staff/waitlist` in the React app (`GET /api/ui/staff/waitlist`: totals, the newest
1,000, and the last 12 weeks' joins against confirmations) and export every row at `/staff/waitlist.csv`. CSV fields
that start with `=`, `+`, `-` or `@` are made inert. The weekly counts are in `waitlist_weeks`, kept up by a trigger
on `waitlist`: counts alone, nothing about anyone, so they outlast the prune and people leaving. A confirmation counts
in the week its row was added. The app sends no analytics anywhere.

`/status` reports the waitlist's size, how many confirmed, and the oldest unconfirmed row's age, next to the job
queue's and the email outbox's, and the days until the app's security.txt expires (`app/src/http/security.txt`,
the site's text with the app's Canonical; `scripts/ci/check-security-txt` fails 60 days before).

## The invite-only beta and sign-in (`app/src/auth/beta.rs`, `email_login.rs`, `sign_in.rs`)

Three ways to sign in, all on the sign-in page (`/login`) and the React app's signed-out screen: Google, GitHub, and
a link by email. Google and GitHub find an account by the provider's permanent ID, else by a verified address; a
Google identity keeps its address as its `login`, which only its owner and staff see (member lists show GitHub logins
alone).

While sign-ups are closed, someone new gets an account only when they're admitted:

- **A beta invitation.** Staff invite a confirmed waitlist address from `/staff/waitlist` (`POST
  /api/ui/staff/waitlist/{id}/invite`), or any address with `beta:invite --email …`. The email links to
  `/join?t=<token>`: opening it remembers the invitation in the browser's session (scanners that open it change
  nothing) and shows the sign-in page. The token is kept hashed, works once and for 14 days, and a resend replaces
  it. Tokens ride in the query, never the path, because request logs and traces record paths. A pending invitation also admits its own address without the link.
- **An organization's invitation** to one of their verified addresses or their GitHub login, so a team in the beta
  brings its teammates; they still accept it in the app. It admits someone new only when it names no account yet,
  its sender is still an admin there, and its sender is staff or came in by a staff beta invitation and has admitted
  fewer than `FLEETLAYER_BETA_ADMISSIONS_PER_PERSON` (10) accounts (`users.admitted_by`): no chains, and a bounded
  number each. Someone it can't admit goes on the waitlist marked with the organization (`invited_to`), for staff. It's single-use and lasts 7 days; the organization's admins
  send it again for a fresh 7 (`POST /api/ui/orgs/{org}/invitations/{id}/resend`, under the daily invitation limits),
  and `/staff` lists every open one for staff to revoke.

Signing up claims the beta invitation before the account is made, so one invitation makes one account even with its
link open in two browsers. Joining clears its token (the row stays as the record of who invited whom) and takes
the account's address and the invitation's off the waitlist, with their waitlist emails.

**The emailed link** (`POST /auth/email`) goes to an address that has an account, that's admitted, or to anyone while
sign-ups are open; the answer is the same page either way. The link (`/auth/email/sign-in?t=…`) opens a page with
one button that posts it back, works once, for 15 minutes, in any browser, and carries the invitation the requesting
browser held. Limits: 3 tries for an address in ten minutes and 10 a day, counted alike whether a link went or not
(so a 429 says nothing about who has an account), and 20 tries an hour per network address (an IPv6 address by its
/64). Both are counted by HMACs; a try that sends nothing keeps the HMAC of the address, not the address.

The hourly prune (beside the waitlist's, under its heartbeat) deletes beta and organization invitations a week after they expire, sign-in
links and tries after a day with their emails, and clears a sent invitation's or link's email body after an hour.

## Accounts, organizations and billing

Carried over from VisualCI and kept working, though only staff use them while the waitlist runs:

- Sign-in with Google, GitHub or an emailed link (above). A development sign-in by email exists only with
  `FLEETLAYER_DEV_LOGIN` outside production.
- Each person gets a personal organization; organizations have admins, members and read-only members, and
  invitations by email or GitHub login.
- An admin deletes an organization (`app/src/auth/org_delete.rs`, slug typed to confirm) unless a hosted plane was
  ever sent to the provisioner, or it's someone's own organization (that goes with the account, sc-10770). A live
  subscription ends with it, so only the billing owner deletes one that has it (other admins are told who that is).
  It ends at once with no refund for the rest of the period, as the terms draft says (`billing::orphans::
  end_with_org`, the one place to change if that rule does): the confirmation says so, its comment keeps the orphan
  handler from refunding it, and whoever gets the billing emails has a receipt (`subscription_ended_with_org`). The
  other members are emailed; its Stripe customer and invoices stay in Stripe. A person deleting their account must
  delete a subscribed organization of their own on its page first.
- Both deletes need a sign-in from the last 10 minutes (`app/src/auth/recent.rs`, sc-10849): each sign-in records its
  time in the session, a delete without a recent one answers 428, and the page offers to sign in again and come back.
- A person deletes their own account (`app/src/auth/account_delete.rs`, address typed to confirm), except while
  they're the billing owner or only admin of an organization with others in it. They leave every organization;
  those only they belong to go with it, under the same rules as an admin's delete. The row is emptied at once (a new
  pid, no name, address or answers; sign-ins, tokens, sessions and invitations to them go) and deleted 30 days later
  (`purge_at`) by the hourly prune. `admin_audit` keeps `account.delete` with the old pid, to delete it again after a
  restore. The address it had is emailed.
- **Terms** (`app/src/auth/terms.rs`, sc-10775): with `FLEETLAYER_TERMS_VERSION` set (and the terms, privacy policy
  and DPA addresses), the app asks a signed-in person who hasn't accepted that version to before anything else, saying
  what changed when they accepted an earlier one. `terms_acceptances` keeps a row per person and version, and one per
  organization they're an admin of. The development sign-in accepts unless posted `terms: false`. Unset, nothing is
  asked.
- Each organization has a **billing owner** (`app/src/auth/billing_owner.rs`): its creator to start with. They manage
  billing (plans, payment methods, invoices, the billing email) whatever their role, as admins do, and billing emails
  go to them unless a billing email is set. Only the billing owner hands the role to another member; when they
  can't, staff do it after checking with the admins (`org:set-billing-owner`, written to `admin_audit`, and the old
  owner is emailed). Until someone else has it, a named billing owner can't be removed, have their role changed by
  anyone else, or leave. Any other member leaves on their own (`POST /api/ui/orgs/{org}/leave`), except the last
  admin (sc-10760). With nobody named, the first admin is the billing owner.
  It's the hook for hosted Fleetlayer's rule that the billing owner can stop future charges with their login alone
  (sc-9503).
- Personal API tokens (`flc_…`, stored hashed) and device sign-in for a CLI.
- **The plan and the trial** (`app/src/billing/`, sc-9503, sc-9579): one plan, Fleetlayer Cloud (`cloud`), $20 per
  person a month with every feature, as a monthly Stripe subscription whose quantity is the member count; Staff for
  DocSpring's own; no free plan. Every member counts as a person, read-only members too, but not DocSpring's staff
  (who join a customer's organization only to help). The seat sync (`app/src/billing/seats.rs`, every minute,
  heartbeat `FLEETLAYER_SEATS_HEARTBEAT_URL`) notices any organization whose subscription's quantity
  (`organizations.seats`, from the webhook) differs from its member count, whatever changed the members, and sets
  it in Stripe. Nothing is charged when members change (sc-11453): the change is prorated onto the next monthly
  invoice (`create_prorations`), so a month has one charge. A subscription that won't renew has no next invoice, so
  there a change is invoiced at once, and stopping renewal first invoices any pending prorations. Checkout starts
  with a seat per member. The webhook also keeps the subscription's discount (`discount_percent`,
  `discount_ends_at`), so the page shows what Stripe bills. While sign-ups are closed (the invite-only beta), Checkout applies the `fleetlayer_beta` coupon:
  50% off the plan's product for 12 months, which is $10 per person (a percentage, since Stripe takes an amount off
  once per invoice, not per seat; storage packs stay full price). Solo, Team and Company were placeholders before
  the decision: a legacy plan or price counts as Fleetlayer Cloud, and the seat sync moves such a subscription onto
  the plan's price (production had none). An organization's trial ends 14 days after its creator signed up, with
  no card (it's the person's trial: organizations made later share its end). Subscribing in the trial starts the
  subscription with the trial's remaining days. `billing::standing` says trial, active, past due, lapsed or staff;
  anything new that costs money checks it. Past due (Stripe retrying a failed payment) counts as paid up for
  `FLEETLAYER_PAST_DUE_DAYS` (14) from the first failure (`organizations.payment_failing_since`), then as lapsed. The billing owner or an admin cancels renewal with the login alone
  (design §2). Storage packs are our own endpoint (Stripe's portal can't change a subscription with more than one
  item), charged or credited at once (`always_invoice`). Anything that charges uses
  `error_if_incomplete`, so a declined card changes nothing, and a subscription whose payment failed takes no
  additions until the card is fixed. The card and invoices go through Stripe's portal. The webhook keeps the plan (from the plan item's lookup key), its seats, status, renewal date, cancellation and
  storage packs on the organization. Only a subscription's own events set its status (Checkout's only records it); an ended subscription keeps its ID so late events can't revive it; a second live subscription shows a notice until one is cancelled, and cancelling the tracked one adopts the other. `unpaid` (Stripe gave up) counts as lapsed.
  The billing contact is emailed when the subscription ends and once when Stripe gives up on a payment (`unpaid`);
  with one plan there's no plan change to announce, and no email can be turned off; Stripe emails each failed payment itself. While the
  plans can be bought, an organization with no plan hears three days before its trial ends and once it's over
  (`app/src/billing/notices.rs`, hourly, once per trial end); one made after its person's trial ended hears nothing. Prices show only in the signed-in app
  (`GET /api/ui/billing/plans` needs a session), never on the waitlist or fleetlayer.ai; `billing::PRICES_DECIDED`
  is set since Nathan decided them (sc-9579). Stripe is optional: without its keys the app runs without billing. Renting a hosted machine will need a card
  whatever the standing.
- **Storage and the spending cap** (`app/src/billing/usage.rs`, sc-9503): each person brings 10 GB of sync and backup
  storage, pooled across the organization (in the trial too; none once lapsed), and storage packs (50 GB for $5 a
  month each) are a quantity on the subscription. Nothing is stored for sync yet: the allowance is what the page
  shows until sync ships. The
  billing owner sets a monthly cap on metered usage. Anything that costs by use calls `usage::charge` before it starts:
  it locks the organization, refuses once lapsed or past the cap (counted per calendar month, UTC), and records the
  charge once per organization by its reference in `usage_charges` (the same reference with other values is an
  error, never a free charge). Nothing is metered yet; reporting charges to Stripe's usage meters
  (with a heartbeat) comes with the first metered item.
- VisualCI's credits are gone: the code in sc-9503, their tables and columns in sc-9596 (production had none).
- Staff pages: sign-ups, the email outbox, feedback and the waitlist.
- Feedback (an agent's report through the API, the app's "What do you need from Fleetlayer?") emails the team once
  (`app/src/domain/feedback_email.rs`, sc-10884): `FeedbackReceived` queues the job, which also runs every minute and
  sends whatever has `notified_at` unset. A request sent before its sender's sign-up email goes in that email instead,
  which marks it sent. `/status`'s `feedback_unemailed` counts feedback still unsent after 30 minutes (alert above 0).

## Hosted planes: getting started (`app/src/planes.rs`, sc-9535)

Behind `FLEETLAYER_ONBOARDING` (off by default; off, the routes and the page are 404s). An organization's page shows
its admins "Set up your control plane", which opens `/<org>/start`: "Where should your control plane run?"

- **Hosted:** a name, which is the plane's address (`<name>.fleetlayer.cloud`): a DNS label of 3 to 40 lowercase
  letters, digits and dashes, starting with a letter, never ending with a dash or holding two in a row, and not one of
  the reserved names (ours, and ones that read as a mail or name server). Names are unique across organizations;
  the form checks as you type (`GET /api/ui/plane-names/{name}`). The region is EU (Germany), the only one offered.
- **Self-hosted:** a link to the getting-started guide on fleetlayer.ai, and "I run my own", which records the choice
  on the organization (`self_hosted_at`, `PUT /api/ui/orgs/{org}/plane-choice`). The Set up card then goes; the
  organization's page says the control plane is self-hosted, with a link back to the getting-started page, where an
  admin can choose hosted instead.

`POST /api/ui/orgs/{org}/planes` (admins only, and only while the organization is in good standing: in its trial or
paid up, else a 402) records the request in `planes` with state `requested`. A person's trial includes one plane.
Each organization records whose trial it shares when it's made (`organizations.trial_user_id`): its creator's, or,
for a creator an organization's invitation admitted, their admitter's. Removing a membership doesn't change it. While
an organization has no subscription, it can't ask for a plane when an organization sharing its trial, itself
included, has one in its trial, counting planes deleted after they were sent (402, "Your trial includes one hosted
plane, and … has it"). Paying lifts that for the organization. **A lapsed organization's plane** (sc-10756, Nathan's
decision; `app/src/billing/lapse.rs`, hourly, only while the plans can be bought): its admins hear at once that it stops
in 7 days (`organizations.lapsed_at`), then its cell is suspended for `unpaid` (the provisioner's `POST
/v1/cells/{name}/suspend`), they hear when its data is deleted (the provisioner's `purge_at`, 30 days after the
suspension) and again a week before, and paying lifts the suspension (`/resume`). The card says when it stops and when
its data goes. Deleting at `purge_at` waits for the provisioner's `DELETE` (sc-10772). `planes:lapses` runs the job at
once. The end-to-end tests run all of this against a fake provisioner (`e2e/fakes/cells.mjs`) that answers only from
the contract's examples and checks the app's signatures. The organization's page shows the
address with its state. One plane per organization for now.

**The customer API** (sc-9504) offers the same with a personal token on the API host: `GET`/`POST
/api/v1/orgs/{org}/planes` and `GET /api/v1/orgs/{org}/planes/{id}`. `DELETE` on a plane is refused (403
`device_signature_required`) until the gate's device chains exist: deleting needs a device's signature, never a login
or token alone (design §2). A deleted plane keeps its row (`deleted_at`). Its name is free again only if its cell was never asked for
(`sent_at`): once the provisioner has been asked, it holds the name for that plane, so the name stays held until a
delete there confirms the cell is gone. Staff release only names never sent to the provisioner.

**Cells** (`app/src/cells.rs`). The app never touches the cluster: a provisioner run by the cells side (sc-9505,
`fleetlayer-cells provision`) makes each cell and picks its release. Every minute, while `FLEETLAYER_CELLS_URL` is set,
the `cells` job asks the provisioner for each `requested` plane (`POST /v1/cells {name, region, plane}`, idempotent
for the same plane) and follows the others (`GET /v1/cells/{name}`), recording the state (`creating`, `ready`,
`failed`, `suspended`) and the cell's address in the cluster (checked: the cell asked about, a bounded host and
port). A cell lost while starting is asked for again; one lost after it ran is an alert, never made again, since a new
cell would be a new, empty plane. The card shows what's wrong on our side (`planes.problem`: `slow` past the time
limits, `lost` for a running cell gone), and a cell that turns `failed` emails the organization's admins once
(`PlaneFailed`); the job's heartbeat alerts the team either way. Requests are signed with the app's Ed25519 key (`Fleetlayer-Signature:
keyid=…,t=…,n=…,sig=…` over the time, a nonce, the method, the host, the path and the body's SHA-256); the provisioner
holds only the public key, refuses a time more than 300 seconds off and a nonce it has already seen. Unset, planes stay `requested`.
The provisioner's answers, by example, come from the public repository's `crates/fleetlayer-cells/contract/provisioner`
(built from the provisioner's own code by its test) into `app/tests/provisioner-contract/`, with the commit in `SOURCE`;
`app/tests/provisioner_contract.rs` sends each example's request through the app's client and checks the request and
what the app reads from the answer. After a change on the cells side, `scripts/refresh-provisioner-contract` copies
them again and that test names any drift.

**The owner sets the plane up** (sc-9504, with the cells side's sc-9507). A running cell's plane has no keys until its
owner's Fleetlayer phone app (Settings, then Plane root) sets it up around the owner's recovery key, with a setup code. The `cells` job records how far
that has gone from each `GET` (`planes.plane_id`, `waiting_for_owner`, `has_root`; a plane ID is checked for shape,
and another one than recorded is an alert, never written, since it would be another plane at the same address). The
plane's card shows the ID, for the owner to compare with the one the app shows. The setup code is never stored: the one
`POST /v1/cells` returns comes while nobody is there to see it, so the app drops it, and the admin who asked for the
plane (any admin, once they aren't one; sc-10760) gets a fresh code (`POST /api/ui/orgs/{org}/planes/{id}/setup-code` → the provisioner's `POST /v1/cells/{name}/setup-code`),
shown once, replacing the one before, usable within about a minute. A plane that's set up (its ID or root recorded,
or the provisioner's 409) gets no new code: its root takes only the code that made its keys.

**The CLI confirms the plane its code belongs to** (sc-10896). The app keeps each new code's SHA-256
(`planes.setup_code_sha256`, replaced with the code), never the code. `GET /api/v1/planes/by-setup-code/{sha256}` (no
sign-in, `app/src/plane_setup.rs`) answers `{plane_id}`: the ID the cells job recorded from the provisioner, which
learns it from the cell inside the cluster, never through the plane's public address; `null` until then, 404 for a hash
no live plane holds. `fleetlayer plane root init` asks it after setting a plane up and refuses to make the root on
another ID, so a wrong or impostor address never gets a root pinned to it.

**Signing in to its dashboard** (sc-9994). Each cell's plane has a view-only dashboard at its own address, which the
`cells` job records (`planes.dashboard_url`, checked as a public `https://` address, like `hooks_url`). Once the plane
runs and is set up, its card links there, and to the dashboard's `/_/browser` page. That page, served by the cell,
makes the browser's key and shows it as a code for the owner's app to pair (Settings, then Plane root, then Browsers).
The key is made on the dashboard's own address because only that address can use it. This app never makes a key, a
person or a pairing (fleetlayer's `docs/browser-keys.md`).

**Names held without a plane.** Reserved names keep ours and the mail ones. Beyond that, staff see every plane asked
for on /staff (`GET /api/ui/staff/planes`) and release a name the provisioner was never asked about (`requested`, never sent)
(`DELETE /api/ui/staff/planes/{id}`): the row goes, the release is written to `admin_audit`, and the organization can
ask again. That's enough while sign-up is invite-only.

**Support access windows** (`app/src/support_staff.rs`, `support_windows.rs`, sc-10773; off unless
`FLEETLAYER_SUPPORT_WINDOWS` is set). Staff read a plane's metadata only in a window one of its owners approved on their
phone, for up to an hour. Staff sign the ask on their own machine (`fleetlayer support ask --print`, with a key the
support CA certified for their user pid) and paste what it printed on `/staff/planes/{id}/support`. The app checks that
it's an ask, for this plane's cell and plane ID, from the staff member signed in, then relays it unchanged
(`POST /v1/cells/{name}/support-windows`). The plane checks the signatures and files the owner's approval. A close is
relayed the same way, signed, or unsigned as a last resort (the plane records it as such). The page follows a waiting
or open window every 5 seconds. Each relayed ask and close is an `admin_audit` row (`support.ask`, `support.close`) with
the window, the ticket and the signing key, whether the plane took it or not. Nothing the app holds can open a window or
read in one: the reading happens in `fleetlayer support` on the staff member's machine. Windows restrict staff and our tools; against the
provider itself (who runs the cluster) they give detection only, so never describe them to customers as protection
from us. The setting stays off everywhere but staging until launch gate sc-10981 makes a hosted plane's approver keys
come only from the owner's device chain (today the operator can enrol one with a sign-in token).

## Retention

How long each kind of personal record is kept. The privacy policy states the same periods: change both together. The
hourly prune (`waitlist_prune` heartbeat) applies them: the features' own prunes, then `app/src/retention.rs`, whose
periods are settings (`FLEETLAYER_RETAIN_*`).

| Record | Kept |
|---|---|
| Unconfirmed waitlist entries | 7 days, with their emails |
| Confirmed waitlist entries | until the person leaves (the row and its emails go at once) |
| Waitlist rate-limit records (keyed hashes) | 1 day |
| Sign-in links and tries (`email_logins`, `sign_in_link` emails) | 1 day |
| Device codes (`device_logins`) | 1 day after they expire |
| Beta and organization invitations nobody used | 7 days after they expire, with their emails |
| The link in a sent `waitlist_confirm`, `waitlist_already`, `beta_invite` or `sign_in_link` email | cleared after an hour |
| Every other sent email's body and data (`welcome`, `invited`, `added_to_org`, `removed_from_org`, `device_sign_in`, `token_created`, `identity_linked`, `billing_owner_changed`, `new_signup`, the billing and plane notices, `org_deleted`, `subscription_ended_with_org`, `account_deleted`) | cleared after 30 days; a failed one 30 days after staff dismiss it |
| Outbox rows (kind, recipient, subject, time) | 1 year; a pending one stays until it's sent |
| Staff actions (`admin_audit`) | 3 years, the security record. It also holds each account deletion, to apply again after a restore, so it must outlive the oldest backup |
| Sign-in sessions | 30 days after their last request (they end after 120 idle minutes) |
| Failed jobs | 30 days |
| People, organizations, memberships, identities, tokens, planes, feedback, terms acceptances | while the account exists; a deleted account is emptied at once and its row goes 30 days later |
| Billing records | in Stripe; their period is still to be decided |

## Error reports

With `FLEETLAYER_SENTRY_DSN` set, `app/src/reporting.rs` sends Sentry every `ERROR` log event and every panic.
Laravel Rust logs each failure (a `5xx`, and a handler's panic, which it catches) at `ERROR`, so a tracing layer is
enough; `WARN` events go along only as breadcrumbs. Sentry starts first in `main`, before the framework wraps its panic
hook. Nothing personal leaves: request and user data are dropped, every string is scrubbed (email addresses, query
strings, credentials in URLs, token-shaped runs), fields named after headers, cookies, addresses or secrets are
removed, and each kind of event is sent at most once a minute per process. No performance tracing.

## Heartbeats

Every scheduled task pushes its result to its own Gatus external endpoint (`FLEETLAYER_<NAME>_HEARTBEAT_URL` and
`_TOKEN`), and checks the work, not just the run:

| Heartbeat | Runs | Fails when |
|---|---|---|
| emails | every minute | a send failed, or the oldest unsent email has waited over half an hour |
| signups | every minute | a sign-up waited too long for the team's email |
| device_prune | daily | the prune failed |
| waitlist_prune | hourly | the prune failed |
| trial_notices | hourly | the run failed, or an organization due a trial email has none queued |
| plane_lapses | hourly | the run failed, or a lapsed organization's plane wasn't suspended or resumed when due (the provisioner refused, couldn't be reached or isn't configured), or one of its emails wasn't queued |
| seats | every minute | the run failed, or Stripe refused or couldn't be reached for a subscription whose seats differ from its member count |
| cells | every minute | the provisioner can't be reached or refuses, a cell failed or is gone under a live plane, a plane waited over 10 minutes to be asked for or a cell over 30 to start |
