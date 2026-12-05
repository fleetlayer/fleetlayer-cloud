// From VisualCI (Apache-2.0), changed: no projects, builds, snapshots or setup; the staff waitlist.
// Shapes of the `/api/ui` and `/auth` JSON responses, kept by hand next to the server's (app/src/auth, billing, waitlist.rs).
import type { CreditOverride } from '../lib/credits'

/** `email`: the sign-in link by email is offered. */
export type Providers = { forges: string[]; email?: boolean; dev_login: boolean }

/** admin: settings, billing, members · member: use the organization · read: look only. */
export type Role = 'admin' | 'member' | 'read'

/** Where a membership came from: an invitation, staff, or making the organization. */
export type MemberSource = 'invite' | 'staff' | 'created'

export type Identity = { forge: string; login: string }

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

export type Plan = {
  id: 'free' | 'team'
  name: string
  price_cents: number
  included_credits: number
  credit_packs: boolean
  /** The Staff plan: no allowance or limit. */
  unlimited?: boolean
}

/** A prepaid pack of credits, used after the month's allowance. */
export type CreditPack = { credits: number; price_cents: number; reload_below: number }

/** An organization's plan and this month's credits. */
export type Usage = {
  plan: Plan
  credits_this_month: number
  included_credits: number
  pack_credits: number
  credit_pack: CreditPack
  auto_reload_packs: number
  reloads_this_month: number
  renews_at: string | null
  out_of_credits: boolean
  /** The Staff plan: no allowance or limit. */
  unlimited?: boolean
  /** A failed payment, to fix in Stripe's portal. */
  billing_problem?: string | null
  /** Automatic reloads stopped after a failed payment, until an admin saves the limit again. */
  reloads_paused?: boolean
  /** Staff raised the monthly credits until a date: `included_credits` is this while it applies. */
  credit_override?: CreditOverride
}

export type OrgSummary = { slug: string; name: string; role: Role; usage: Usage }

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
  notifications: Notifications
}

/** An invitation to an organization, waiting for the signed-in person's answer. */
export type PendingInvitation = {
  id: string
  organization: { slug: string; name: string }
  role: 'admin' | 'member' | 'read'
  invited_by: string | null
  created_at: string
}

/** Emails people can turn off; security emails, billing problems and running out of credits always go. */
export type Notifications = { low_credits: boolean; receipts: boolean }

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
export type EmailPreview = { label: string; kind: string; subject: string; text: string; html: string; can_turn_off: boolean }

export type HeardAboutOption = { key: string; label: string; short_label: string; detail_label: string | null }

export type Signup = { name: string; email: string; login: string | null; created_at: string; heard_about: string | null }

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

export type UsageEntry = {
  credits: number
  kind: string
  reference: string | null
  created_at: string
}

export type Org = OrgSummary & {
  subscribed: boolean
  /** Where billing emails go instead of the billing owner (for those who manage billing). */
  billing_email: string | null
  /** Admins and the billing owner manage billing. */
  can_manage_billing?: boolean
  history: UsageEntry[]
  members: Member[]
  /** Pending invitations; admins only. */
  invitations: Invitation[]
}

export type Token = { id: number; name: string; prefix: string; last_used_at: string | null; created_at: string }

export type PlansData = {
  plans: Plan[]
  credit_pack: CreditPack
  max_auto_reload_packs: number
  stripe_enabled: boolean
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
  entries: WaitlistEntry[]
}

// Hosted planes (sc-9535): an organization's request for a control plane of its own, while FLEETLAYER_ONBOARDING is on.
export type PlaneState = 'requested' | 'creating' | 'ready' | 'failed'

export interface Plane {
  id: string
  name: string
  /** `<name>.fleetlayer.cloud` */
  address: string
  region: string
  state: PlaneState
  created_at: string
}

export interface Planes {
  planes: Plane[]
  can_create: boolean
  /** An admin said the organization runs its own plane: the app stops offering a hosted one. */
  self_hosted: boolean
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
  organization: { slug: string; name: string }
  created_by: string | null
  created_at: string
}
