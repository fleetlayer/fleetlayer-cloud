// From VisualCI (Apache-2.0), changed: no projects, builds, snapshots or setup; the staff waitlist.
// Shapes of the `/api/ui` and `/auth` JSON responses, kept by hand next to the server's (app/src/auth, billing, waitlist.rs).

/** `email`: the sign-in link by email is offered. */
export type Providers = { forges: string[]; email?: boolean; dev_login: boolean }

/** admin: settings, billing, members · member: use the organization · read: look only. */
export type Role = 'admin' | 'member' | 'read'

/** Where a membership came from: an invitation, staff, or making the organization. */
export type MemberSource = 'invite' | 'staff' | 'created'

type Identity = { forge: string; login: string }

export type Member = {
  id: string
  name: string
  /** Admins only (null for others). */
  email: string | null
  avatar_url: string | null
  login: string | null
  identities: Identity[]
  role: Role
  source: MemberSource
  since: string
  /** The member who looks after the bill. */
  billing_owner?: boolean
  /** The member is the person looking. */
  you?: boolean
}

/** A pending invitation, for its organization's admins. It lasts 7 days from when it was last sent. */
export type Invitation = {
  id: string
  invitee: string
  role: Role
  created_at: string
  expires_at?: string
  /** Past `expires_at`: it no longer works until an admin sends it again. */
  expired?: boolean
  /** It names nobody with an account, and its sender can't let someone new into the beta: they wait for staff. */
  waits_for_staff?: boolean
}

/** An open invitation to an organization, for staff (`GET /api/ui/staff/invitations`). */
export type StaffInvitation = {
  id: string
  invitee: string
  role: Role
  organization: { slug: string; name: string }
  invited_by: string | null
  sends: number
  created_at: string
  expires_at: string
}

/** The plan (`GET /api/ui/billing/plans`). Its price, per person a month, is null until it's decided, except with
 * Stripe's test key. */
type Plan = {
  id: 'cloud'
  name: string
  summary: string
  price_cents: number | null
  /** Sync and backup storage included per person, in GB, pooled across the organization. */
  storage_gb: number
}

/** Where an organization stands: staff (never billed), a paid-up subscription, one whose payment failed, in its trial,
 * or past the trial with no plan. */
type Standing = 'staff' | 'active' | 'past_due' | 'trial' | 'lapsed'

/** An organization's plan and standing. */
export type BillingSummary = {
  /** The plan it pays for (or Staff); null in the trial or lapsed. */
  plan: { id: string; name: string } | null
  standing: Standing
  /** Why a lapsed organization has no plan: its trial ended, its subscription ended, or a payment wasn't made in time
   * (`unpaid`: the subscription is still live in Stripe, and paying its open invoice brings the plan back). */
  lapsed?: 'trial' | 'ended' | 'unpaid' | null
  /** Everyone in the organization, read-only members too: each counts as a person. */
  people: number
  /** The people the subscription bills for, once Stripe reports it; it follows `people` within a minute or so. */
  seats: number | null
  /** The subscription's discount (the beta's coupon) while it lasts: percent off the plan, and when it ends. */
  discount?: { percent_off: number; ends_at: string | null } | null
  trial_ends_at: string
  /** When the subscription renews, or stops if `cancel_at_period_end`. */
  renews_at: string | null
  cancel_at_period_end: boolean
  /** In the subscription's own trial days (it started during the organization's trial): first charged at `renews_at`. */
  trialing: boolean
  /** A failed payment, to fix in Stripe's portal. */
  billing_problem: string | null
  /** While a payment fails (`past_due`): when the organization lapses unless it's paid. */
  payment_due_by?: string | null
  /** Sync and backup storage: the plan's for each person, pooled (in the trial too, none once lapsed), plus packs. */
  storage: { included_gb: number; per_person_gb: number; packs: number; pack_gb: number; total_gb: number }
  /** The most metered usage may cost in a calendar month (UTC); null is no cap. */
  monthly_cap_cents: number | null
}

type OrgSummary = { slug: string; name: string; role: Role; billing: BillingSummary }

export type Me = {
  user: { name: string; email: string; login: string | null; identities: Identity[]; avatar_url: string | null }
  /** Forges this server can sign in with (`github`). */
  forges: string[]
  organizations: OrgSummary[]
  /** Invitations waiting for this person to accept or decline. */
  invitations?: PendingInvitation[]
  /** Staff (users.staff): can read customers' feedback. */
  staff?: boolean
  /** Ask "How did you hear about Fleetlayer?" (once, after sign-up). */
  heard_about_pending?: boolean
  heard_about_options?: HeardAboutOption[]
  /** Emails this person can turn off. */
  /** What stops this person deleting their account, one line each; empty when nothing does. */
  delete_blocked?: string[]
  /** The terms to accept before using the app; null when none are set. */
  terms?: Terms | null
}

/** The published terms, privacy policy and DPA, and whether the person accepted this version (sc-10775). */
export type Terms = {
  version: string
  terms_url: string | null
  privacy_url: string | null
  dpa_url: string | null
  changes_url: string | null
  accepted: boolean
  /** The newest earlier version they accepted: the terms changed since. */
  accepted_before: string | null
}

/** An invitation to an organization, waiting for the signed-in person's answer. */
type PendingInvitation = {
  id: string
  organization: { slug: string; name: string }
  role: 'admin' | 'member' | 'read'
  invited_by: string | null
  created_at: string
}

/** Emails people can turn off; security emails and billing problems always go. */

/** One email template rendered with sample data (staff preview). */
/** A failed email nobody has retried or dismissed: /status pages until it's resolved. */
export type FailedEmail = {
  id: number
  kind: string
  recipient: string
  org: string | null
  attempts: number
  last_error: string | null
  created_at: string
  failed_at: string
}
export type EmailPreview = {
  label: string
  kind: string
  subject: string
  text: string
  html: string
}

export type HeardAboutOption = { key: string; label: string; short_label: string; detail_label: string | null }

export type Signup = {
  name: string
  email: string
  login: string | null
  created_at: string
  heard_about: string | null
}

/** One piece of feedback an agent sent about Fleetlayer (support_send or the API), for staff. */
export type StaffFeedback = {
  id: number
  title: string
  kind: string
  description: string
  impact: string | null
  task: string | null
  tool: string | null
  error: string | null
  suggestion: string | null
  session: string | null
  channel: string
  client: string | null
  request_ids: string[] | null
  agent: unknown
  user: { email: string; name: string | null } | null
  created_at: string
  notified_at: string | null
}

export type Org = OrgSummary & {
  /** Where billing emails go instead of the billing owner (for those who manage billing). */
  billing_email: string | null
  /** Admins and the billing owner manage billing. */
  can_manage_billing?: boolean
  /** Metered usage this calendar month (UTC), for those who manage billing. */
  spending?: { cap_cents: number | null; this_month_cents: number } | null
  members: Member[]
  /** Pending invitations; admins only. */
  invitations: Invitation[]
  /** Why it can't be deleted, or null when an admin can delete it. */
  delete_blocked?: string | null
}

export type Token = { id: number; name: string; prefix: string; last_used_at: string | null; created_at: string }

export type PlansData = {
  plans: Plan[]
  trial_days: number
  /** While the invite-only beta runs: the discount Checkout applies, off the plan for its first months. */
  beta: { percent_off: number; months: number } | null
  /** The prices are the real ones; until then they're placeholders, shown only with Stripe's test key. */
  prices_decided: boolean
  /** Plans can be bought here: Stripe is set up, and the prices are decided or it's a test key. */
  stripe_enabled: boolean
  /** A storage pack: more storage on top of the plan's, monthly. Its price is null like the plans'. */
  storage_pack: { gb: number; price_cents: number | null }
  max_storage_packs: number
}

/** Who joined the waitlist: on the form (`form`) or by signing in with GitHub before there was room (`github`). */
export type WaitlistEntry = {
  id: string
  email: string
  use_case: 'own' | 'team' | null
  note: string | null
  handle: string | null
  source: 'form' | 'github' | 'google'
  github_login: string | null
  /** The organization whose invitation they signed in with, when it couldn't admit them (sc-10757). */
  invited_to: string | null
  created_at: string
  confirmed_at: string | null
  /** The pending beta invitation: when it was last sent, and when its link stops working. */
  invited_at: string | null
  invite_expires_at: string | null
}

/** `GET /api/ui/staff/waitlist`: the counts and the newest 1,000 entries. */
export type Waitlist = {
  total: number
  confirmed: number
  last_7_days: number
  /** Beta invitations still pending, and those that made an account. */
  invited: number
  joined: number
  /** The last 12 weeks, newest first: joins that week, and how many of those confirmed. Kept apart from the list, so
   * they outlast the prune of unconfirmed addresses and people leaving. */
  weeks: WaitlistWeek[]
  entries: WaitlistEntry[]
}

/** A week (its Monday, `YYYY-MM-DD`) of joins and confirmations. */
export type WaitlistWeek = { week: string; submitted: number; confirmed: number }

// Hosted planes (sc-9535): an organization's request for a control plane of its own, while FLEETLAYER_ONBOARDING is on.
export type PlaneState = 'requested' | 'creating' | 'ready' | 'failed' | 'suspended'

export interface Plane {
  id: string
  name: string
  /** Its host: the one its cell publishes once it runs (`api_url`'s), and before that the name it's kept under. */
  address: string
  /** Its own https address once it runs, as its cell publishes it (`https://<name>.<zone>`): what nodes join and the
   * owner's apps open. Null before then, and on a cluster without TLS. */
  api_url?: string | null
  region: string
  state: PlaneState
  created_at: string
  /** Where services send the plane's webhooks (`https://…`), once it runs; null when none is published. */
  hooks_url: string | null
  dashboard_url: string | null
  /** How far its owner has set it up, from the cell's last report. */
  setup: {
    /** `fk_…` (`fp_…` for a plane set up by hand), once the owner's app has set it up: compare it with the one the app shows. */
    plane_id: string | null
    /** It runs and waits for its owner's app with a setup code. */
    waiting_for_owner: boolean
    /** The owner has made the plane's root. */
    has_root: boolean
    /** The owner signed rules of their own; until then the plane runs on the built-in ones. */
    own_policy?: boolean
    /** Who may get its setup codes: the admin who asked for it, while they're an admin (`you`: the person asking);
     * null when any admin may. */
    codes_by?: { name: string; you: boolean } | null
  }
  /** Its organization lapsed: when it stops (`stops_at`), or that it's stopped for payment and when its data is
   * deleted (`purge_at`). Absent or null otherwise. */
  /** What's wrong on our side, as the last check saw it: `slow` (taking too long to start) or `lost` (its cell is
   * gone). The team is alerted either way. */
  problem?: 'slow' | 'lost' | null
  lapse?: { suspended: boolean; stops_at?: string; purge_at?: string | null } | null
}

/** A new setup code, shown once: the app doesn't keep it. */
export interface SetupCode {
  setup_code: string
  /** When the cell takes it (about a minute). */
  usable_at: string
}

export interface Planes {
  planes: Plane[]
  can_create: boolean
  /** An admin said the organization runs its own plane: the app stops offering a hosted one. */
  self_hosted: boolean
  /** Hosted planes start on this server (a provisioner is set): a kept name is asked for at the next sync. */
  hosted_open: boolean
  domain: string
  regions: { key: string; label: string }[]
}

export interface PlaneNameCheck {
  available: boolean
  problem: string | null
}

/** A plane asked for, as staff see it. */
export interface StaffPlane {
  id: string
  name: string
  address: string
  state: PlaneState
  /** Nothing runs behind it (requested or failed), so staff can release the name. */
  releasable: boolean
  /** Its cell was asked for, so it can have support windows. */
  sent: boolean
  deleted_at: string | null
  organization: { slug: string; name: string }
  created_by: string | null
  created_at: string
}
