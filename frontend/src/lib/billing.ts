import type { BillingSummary } from '../api/types'

const DAY = 86_400_000
const date = new Intl.DateTimeFormat('en', { day: 'numeric', month: 'short', year: 'numeric' })

/** `2026-12-19T09:00:00Z` → "19 Dec 2026". */
export const billingDate = (iso: string) => date.format(new Date(iso))

/** Whole days left until `iso` (0 on its last day, never negative). */
export function daysLeft(iso: string, now = Date.now()): number {
  return Math.max(0, Math.floor((new Date(iso).getTime() - now) / DAY))
}

/** A short line for an organization's plan: "Team", "Trial, 6 days left", "No plan". */
export function billingLabel(b: BillingSummary, now = Date.now()): string {
  switch (b.standing) {
    case 'staff':
      return 'Staff'
    case 'active':
      return b.plan?.name ?? 'Subscribed'
    case 'past_due':
      return `${b.plan?.name ?? 'Subscription'}, payment failed`
    case 'trial': {
      const days = daysLeft(b.trial_ends_at, now)
      return days === 0 ? 'Trial, last day' : `Trial, ${days} ${days === 1 ? 'day' : 'days'} left`
    }
    case 'lapsed':
      return 'No plan'
  }
}
