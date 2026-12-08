// From VisualCI (Apache-2.0), changed: no projects, builds, snapshots, comments, repositories or MCP connections; the
// staff waitlist.
import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ApiError, del, get, patch, post, request } from './client'
import type {
  EmailPreview,
  FailedEmail,
  Invitation,
  Notifications,
  Token,
  Member,
  Role,
  Me,
  Org,
  PlansData,
  Providers,
  Signup,
  StaffFeedback,
  StaffInvitation,
  Waitlist,
} from './types'
import type { Plane, PlaneNameCheck, Planes, SetupCode, StaffPlane } from './types'
import { planeUnsettled } from './plane-state'

const enc = encodeURIComponent
const orgPath = (org: string) => `/api/ui/orgs/${enc(org)}`

export const keys = {
  me: ['me'] as const,
  providers: ['providers'] as const,
  org: (org: string) => ['org', org] as const,
  plans: ['plans'] as const,
  userTokens: ['user-tokens'] as const,
}

export function useStaffFeedback() {
  return useQuery({
    queryKey: ['staff', 'feedback'],
    queryFn: () => get<{ feedback: StaffFeedback[] }>('/api/ui/staff/feedback'),
  })
}

/** The waitlist's counts and newest entries (staff). */
export function useStaffWaitlist() {
  return useQuery({ queryKey: ['staff', 'waitlist'], queryFn: () => get<Waitlist>('/api/ui/staff/waitlist') })
}

/** Staff: invite a confirmed waitlist address to the beta, or send it a fresh link. */
export function useInviteFromWaitlist() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => post<{ email: string; expires_at: string }>(`/api/ui/staff/waitlist/${enc(id)}/invite`),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['staff', 'waitlist'] }),
  })
}

/** The signed-in user, or null when signed out (401). */
export function useMe() {
  return useQuery({
    queryKey: keys.me,
    queryFn: async () => {
      try {
        return await get<Me>('/api/ui/me')
      } catch (e) {
        if (e instanceof ApiError && e.status === 401) return null
        throw e
      }
    },
    staleTime: 60_000,
  })
}

export function useProviders(enabled = true) {
  return useQuery({
    queryKey: keys.providers,
    queryFn: () => get<Providers>('/auth/providers'),
    staleTime: Infinity,
    enabled,
  })
}

export function useOrg(org: string) {
  return useQuery({ queryKey: keys.org(org), queryFn: () => get<Org>(orgPath(org)) })
}

export function usePlans() {
  return useQuery({ queryKey: keys.plans, queryFn: () => get<PlansData>('/api/ui/billing/plans'), staleTime: 300_000 })
}

export function useDevLogin() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (email: string) => post('/auth/dev-login', { email }),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.me }),
  })
}

export function useLogout() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: () => post('/auth/logout'),
    // A full navigation to the app's `/`, which the server answers with its waitlist page once signed out (clearing
    // the cache alone left the page on screen until a refresh, since the mounted queries kept their old data).
    onSuccess: () => {
      qc.setQueryData(keys.me, null)
      qc.clear()
      window.location.assign('/')
    },
  })
}

/** Accept or decline an invitation for the signed-in person; either way it leaves their list. */
export function useInvitationAnswer() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (v: { id: string; answer: 'accept' | 'decline' }) =>
      post<{ slug?: string }>(`/api/ui/invitations/${enc(v.id)}/${v.answer}`, {}),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.me }),
  })
}

export function useCreateOrg() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (v: { slug: string; name: string }) => post<{ slug: string }>('/api/ui/orgs', v),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.me }),
  })
}

export function useInvite(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (v: { invitee: string; role: Role }) => post(`${orgPath(org)}/invitations`, v),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.org(org) }),
  })
}

export function useWithdrawInvitation(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => del(`${orgPath(org)}/invitations/${enc(id)}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.org(org) }),
  })
}

/** Admins: email a pending invitation again, expired or not; it lasts 7 days from now. */
export function useResendInvitation(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => post<Invitation>(`${orgPath(org)}/invitations/${enc(id)}/resend`),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.org(org) }),
  })
}

export function useUpdateMember(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (v: { id: string; role: Role }) =>
      patch<{ members: Member[] }>(`${orgPath(org)}/members/${enc(v.id)}`, { role: v.role }),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.org(org) }),
  })
}

export function useRemoveMember(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => del(`${orgPath(org)}/members/${enc(id)}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.org(org) }),
  })
}

/** Delete the organization (admins), with its slug typed again to confirm. */
export function useDeleteOrg(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (confirm: string) => request('DELETE', orgPath(org), { confirm }),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.me }),
  })
}

/** Leave the organization (not its billing owner or last admin). */
export function useLeaveOrg(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: () => post(`${orgPath(org)}/leave`, {}),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.me }),
  })
}

/** Hand the billing owner's role to another member (the billing owner). */
export function useSetBillingOwner(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (member: string) => request('PUT', `${orgPath(org)}/billing-owner`, { member }),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.org(org) }),
  })
}

/** Stripe Checkout for a plan: the browser goes to Stripe and comes back to the billing page. */
export function useCheckout(org: string) {
  return useMutation({
    mutationFn: (plan: string) => post<{ url: string }>(`${orgPath(org)}/billing/checkout`, { plan }),
    onSuccess: ({ url }) => window.location.assign(url),
  })
}

/** Stop the subscription at the end of the period (`true`), or keep it renewing (`false`). The login is enough. */
export function useSetRenewal(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (cancel: boolean) =>
      post<{ cancel_at_period_end: boolean }>(`${orgPath(org)}/billing/${cancel ? 'cancel' : 'resume'}`, {}),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.org(org) }),
  })
}

/** Switch the subscription to another plan; Stripe charges or credits the difference at once. */
export function useSwitchPlan(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (plan: string) => request<{ plan: string }>('PUT', `${orgPath(org)}/billing/plan`, { plan }),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.org(org) }),
  })
}

/** How many storage packs the subscription has. */
export function useSetStorage(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (packs: number) => request<{ packs: number }>('PUT', `${orgPath(org)}/billing/storage`, { packs }),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.org(org) }),
  })
}

/** The monthly spending cap on metered usage, in cents; null removes it. */
export function useSetCap(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (cap_cents: number | null) =>
      request<{ cap_cents: number | null }>('PUT', `${orgPath(org)}/billing/cap`, { cap_cents }),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.org(org) }),
  })
}

/** Stripe's customer portal: the card, the plan, invoices, cancelling. */
export function useBillingPortal(org: string) {
  return useMutation({
    mutationFn: () => post<{ url: string }>(`${orgPath(org)}/billing/portal`, {}),
    onSuccess: ({ url }) => window.location.assign(url),
  })
}

/** The signed-in user's personal access tokens (`flc_...`), for the API and scripts. */
export function useUserTokens() {
  return useQuery({ queryKey: keys.userTokens, queryFn: () => get<{ tokens: Token[] }>('/api/ui/me/tokens') })
}

export function useCreateUserToken() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (name: string) => post<{ token: string }>('/api/ui/me/tokens', { name }),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.userTokens }),
  })
}

export function useDeleteUserToken() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (id: number) => del(`/api/ui/me/tokens/${id}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.userTokens }),
  })
}

export function useStaffEmails() {
  return useQuery({
    queryKey: ['staff', 'emails'],
    queryFn: () => get<{ emails: EmailPreview[]; failed: FailedEmail[] }>('/api/ui/staff/emails'),
  })
}

/** Retry a failed email, or dismiss it as handled (staff). */
export function useResolveEmail() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (v: { id: number; action: 'retry' | 'dismiss' }) =>
      post(`/api/ui/staff/emails/${v.id}/resolve`, { action: v.action }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['staff', 'emails'] }),
  })
}

/** Turn receipt emails (plan changes) on or off for yourself. */
export function useUpdateNotifications() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (n: Partial<Notifications>) => patch<Notifications>('/api/ui/me/notifications', n),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.me }),
  })
}

/** Where an organization's billing emails go (empty: its admins). */
export function useBillingEmail(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (billing_email: string) =>
      request<{ billing_email: string | null }>('PUT', `${orgPath(org)}/billing-email`, { billing_email }),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.org(org) }),
  })
}

export function useStaffSignups() {
  return useQuery({
    queryKey: ['staff', 'signups'],
    queryFn: () => get<{ signups: Signup[] }>('/api/ui/staff/signups'),
  })
}

/** Staff: every open invitation to an organization. */
export function useStaffInvitations() {
  return useQuery({
    queryKey: ['staff', 'invitations'],
    queryFn: () => get<{ invitations: StaffInvitation[] }>('/api/ui/staff/invitations'),
  })
}

/** Staff: revoke an open invitation. */
export function useRevokeInvitation() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => del(`/api/ui/staff/invitations/${enc(id)}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['staff', 'invitations'] }),
  })
}

/** "How did you hear about Fleetlayer?": an answer, or Skip. */
export function useHeardAbout() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (answer: { source: string; detail?: string } | { skip: true }) =>
      post('/api/ui/me/heard-about', answer),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.me }),
  })
}

/** "What do you need from Fleetlayer?": the team gets it by email and replies to `email`. */
export function useSendRequest() {
  return useMutation({ mutationFn: (text: string) => post<{ email: string }>('/api/ui/requests', { text }) })
}

export type PaymentMethod = {
  id: string
  type: string
  brand: string | null
  last4: string | null
  exp_month: number | null
  exp_year: number | null
  default: boolean
}

export type Invoice = {
  id: string
  number: string | null
  created: number
  description: string | null
  total: number
  currency: string
  status: 'draft' | 'open' | 'paid' | 'uncollectible' | 'void'
  pdf: string | null
  url: string | null
}

/** The organization's saved payment methods (admins only). */
export function usePaymentMethods(org: string) {
  return useQuery({
    queryKey: ['payment-methods', org],
    queryFn: () => get<{ methods: PaymentMethod[] }>(`${orgPath(org)}/billing/payment-methods`),
  })
}

/** "Add payment method": off to Stripe Checkout (setup mode), which comes back to the tab. */
export function useAddPaymentMethod(org: string) {
  return useMutation({
    mutationFn: () => post<{ url: string }>(`${orgPath(org)}/billing/payment-methods/setup`, {}),
    onSuccess: ({ url }) => window.location.assign(url),
  })
}

export function useMakeDefaultMethod(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => post(`${orgPath(org)}/billing/payment-methods/${enc(id)}/default`, {}),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['payment-methods', org] }),
  })
}

export function useRemoveMethod(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => del(`${orgPath(org)}/billing/payment-methods/${enc(id)}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['payment-methods', org] }),
  })
}

/** The organization's Stripe invoices, newest first, 20 a page (Stripe's cursor). */
export function useInvoices(org: string) {
  return useInfiniteQuery({
    queryKey: ['invoices', org],
    initialPageParam: '',
    queryFn: ({ pageParam }) =>
      get<{ invoices: Invoice[]; has_more: boolean }>(
        `${orgPath(org)}/billing/invoices${pageParam ? `?after=${enc(pageParam)}` : ''}`,
      ),
    getNextPageParam: (last) =>
      last.has_more && last.invoices.length ? last.invoices[last.invoices.length - 1].id : undefined,
  })
}

// Hosted planes (sc-9535). The list answers 404 while FLEETLAYER_ONBOARDING is off: `null` then, and nothing shows.
/** A new setup code for the plane, replacing the one before. Never cached: it's shown once. */
export function useSetupCode(org: string, plane: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: () => post<SetupCode>(`${orgPath(org)}/planes/${plane}/setup-code`, {}),
    // A 409 means it's set up already: the list says so
    onError: () => qc.invalidateQueries({ queryKey: ['planes', org] }),
  })
}

export function usePlanes(org: string) {
  return useQuery({
    queryKey: ['planes', org],
    refetchInterval: (query) => {
      const data = query.state.data
      return data?.planes.some((p) => planeUnsettled(p, data.hosted_open)) ? 10_000 : false
    },
    queryFn: async () => {
      try {
        return await get<Planes>(`${orgPath(org)}/planes`)
      } catch (e) {
        if (e instanceof ApiError && e.status === 404) return null
        throw e
      }
    },
  })
}

export function usePlaneName(name: string) {
  return useQuery({
    queryKey: ['plane-name', name],
    queryFn: () => get<PlaneNameCheck>(`/api/ui/plane-names/${enc(name)}`),
    enabled: name.length > 0,
    staleTime: 10_000,
  })
}

export function useCreatePlane(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (v: { name: string; region: string }) => post<{ plane: Plane }>(`${orgPath(org)}/planes`, v),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['planes', org] }),
  })
}

/** An admin says the organization runs its own plane, or no longer does. */
export function usePlaneChoice(org: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (self_hosted: boolean) => request('PUT', `${orgPath(org)}/plane-choice`, { self_hosted }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['planes', org] }),
  })
}

/** Staff: every plane asked for, and whether support windows are on; `null` while onboarding is off. */
export function useStaffPlanes() {
  return useQuery({
    queryKey: ['staff', 'planes'],
    queryFn: async () => {
      try {
        return await get<{ planes: StaffPlane[]; support_windows: boolean }>('/api/ui/staff/planes')
      } catch (e) {
        if (e instanceof ApiError && e.status === 404) return null
        throw e
      }
    },
  })
}

/** Staff: release a held plane name. */
export function useReleasePlaneName() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => del(`/api/ui/staff/planes/${enc(id)}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['staff', 'planes'] }),
  })
}
