import { afterEach, describe, expect, it, vi } from 'vitest'
import { cleanup, render } from '@testing-library/react'
import type { BillingSummary, Member } from '../api/types'
import { billingDate } from '../lib/billing'

vi.mock('@tanstack/react-router', () => ({
  Link: ({ children }: { children: React.ReactNode }) => <a href="/acme/billing">{children}</a>,
}))
const { PaymentFailing } = await import('../components/PaymentFailing')
afterEach(cleanup)

const billing = (over: Partial<BillingSummary>): BillingSummary => ({
  plan: { id: 'cloud', name: 'Fleetlayer Cloud' },
  standing: 'past_due',
  trial_ends_at: '2026-11-01T00:00:00Z',
  renews_at: null,
  cancel_at_period_end: false,
  trialing: false,
  billing_problem: null,
  payment_due_by: '2026-12-19T09:00:00Z',
  people: 1,
  seats: 1,
  storage: { included_gb: 0, per_person_gb: 10, packs: 0, pack_gb: 0, total_gb: 0 },
  monthly_cap_cents: null,
  ...over,
})
const grace: Member = {
  id: 'g',
  name: 'Grace',
  email: null,
  avatar_url: null,
  login: null,
  identities: [],
  role: 'member',
  source: 'invite',
  since: '2026-12-01T00:00:00Z',
  billing_owner: true,
}

describe('the failed-payment banner (sc-10760)', () => {
  it('says by when, what stops, and links whoever can pay to billing', () => {
    const { getByRole } = render(
      <PaymentFailing org="acme" name="Acme" billing={billing({})} members={[grace]} canPay hostedPlane />,
    )
    const alert = getByRole('alert')
    expect(alert.textContent).toContain(
      `A payment for Acme failed. Pay by ${billingDate('2026-12-19T09:00:00Z')} to keep the Fleetlayer Cloud plan.`,
    )
    expect(alert.textContent).toContain('its hosted plane stops a week later')
    expect(getByRole('link', { name: 'Update the payment method' })).toBeTruthy()
  })

  it('names the billing owner to anyone who can’t pay, and says nothing in good standing', () => {
    const { getByRole, queryByRole, rerender } = render(
      <PaymentFailing
        org="acme"
        name="Acme"
        billing={billing({})}
        members={[grace]}
        canPay={false}
        hostedPlane={false}
      />,
    )
    expect(getByRole('alert').textContent).toContain('Grace, its billing owner, can update the payment method.')
    expect(getByRole('alert').textContent).not.toContain('hosted plane')
    rerender(
      <PaymentFailing
        org="acme"
        name="Acme"
        billing={billing({ standing: 'active' })}
        members={[grace]}
        canPay
        hostedPlane
      />,
    )
    expect(queryByRole('alert')).toBeNull()
  })
})
