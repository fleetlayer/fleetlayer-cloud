import { describe, expect, it } from 'vitest'
import type { BillingSummary } from '../api/types'
import { billingLabel, daysLeft } from '../lib/billing'

const now = Date.parse('2026-12-05T12:00:00Z')
const base: BillingSummary = {
  plan: null,
  standing: 'trial',
  trial_ends_at: '2026-12-19T12:00:00Z',
  renews_at: null,
  cancel_at_period_end: false,
  trialing: false,
  billing_problem: null,
  people: 1,
  seats: null,
  storage: { included_gb: 10, per_person_gb: 10, packs: 0, pack_gb: 50, total_gb: 10 },
  monthly_cap_cents: null,
}

describe('an organization’s plan in a line', () => {
  it('counts the trial’s days down to its last', () => {
    expect(billingLabel(base, now)).toBe('Trial, 14 days left')
    expect(billingLabel({ ...base, trial_ends_at: '2026-12-06T13:00:00Z' }, now)).toBe('Trial, 1 day left')
    expect(billingLabel({ ...base, trial_ends_at: '2026-12-05T18:00:00Z' }, now)).toBe('Trial, last day')
    expect(daysLeft('2026-12-01T00:00:00Z', now)).toBe(0)
  })

  it('names the plan, a failed payment, staff and no plan', () => {
    const cloud = { id: 'cloud', name: 'Fleetlayer Cloud' }
    expect(billingLabel({ ...base, standing: 'active', plan: cloud }, now)).toBe('Fleetlayer Cloud')
    expect(billingLabel({ ...base, standing: 'past_due', plan: cloud }, now)).toBe('Fleetlayer Cloud, payment failed')
    expect(billingLabel({ ...base, standing: 'staff', plan: { id: 'staff', name: 'Staff' } }, now)).toBe('Staff')
    expect(billingLabel({ ...base, standing: 'lapsed' }, now)).toBe('No plan')
  })
})
