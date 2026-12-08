import { afterEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import type { Org, PlansData } from '../api/types'

const setStorage = vi.fn()
const setCap = vi.fn()
const idle = { mutate: vi.fn(), isPending: false, isError: false, error: null, variables: undefined }
vi.mock('../api/hooks', () => ({
  useSetStorage: () => ({ ...idle, mutate: setStorage }),
  useSetCap: () => ({ ...idle, mutate: setCap }),
}))
vi.mock('@tanstack/react-router', () => ({ Link: () => null, useParams: () => ({}) }))

afterEach(cleanup)

const { Storage, SpendingCap } = await import('../pages/BillingPage')

const plans: PlansData = {
  plans: [],
  trial_days: 14,
  beta: null,
  prices_decided: true,
  stripe_enabled: true,
  storage_pack: { gb: 50, price_cents: 500 },
  max_storage_packs: 40,
}

function org(standing: Org['billing']['standing'], packs = 0): Org {
  return {
    slug: 'acme',
    name: 'Acme',
    role: 'admin',
    billing_email: null,
    members: [],
    invitations: [],
    billing: {
      plan: standing === 'active' ? { id: 'cloud', name: 'Fleetlayer Cloud' } : null,
      standing,
      trial_ends_at: '2026-12-19T12:00:00Z',
      renews_at: null,
      cancel_at_period_end: false,
      trialing: false,
      billing_problem: null,
      people: 5,
      seats: 5,
      storage: { included_gb: 50, per_person_gb: 10, packs, pack_gb: 50, total_gb: 50 + packs * 50 },
      monthly_cap_cents: null,
    },
  }
}

describe('storage packs', () => {
  it('lets the billing owner change them with a plan', () => {
    render(<Storage org={org('active', 2)} plans={plans} canPay />)
    expect(screen.getByText('150 GB')).toBeTruthy()
    expect(screen.getByText(/2 storage packs/)).toBeTruthy()
    fireEvent.change(screen.getByLabelText('Storage packs'), { target: { value: '41' } })
    expect((screen.getByText('Save') as HTMLButtonElement).disabled).toBe(true)
    fireEvent.change(screen.getByLabelText('Storage packs'), { target: { value: '3' } })
    fireEvent.click(screen.getByText('Save'))
    expect(setStorage).toHaveBeenCalledWith(3)
  })

  it('pools the trial’s storage per person, and waits for a subscription', () => {
    render(<Storage org={org('trial')} plans={plans} canPay />)
    expect(screen.getByText('(10 GB for each of its 5 people)')).toBeTruthy()
    expect(screen.getByText(/once the organization subscribes/)).toBeTruthy()
    expect(screen.queryByLabelText('Storage packs')).toBeNull()
  })
})

describe('the spending cap', () => {
  it('saves dollars as cents, and empty as no cap', () => {
    render(<SpendingCap org="acme" spending={{ cap_cents: 5000, this_month_cents: 1234 }} />)
    expect(screen.getByText('used this month of a $50 cap')).toBeTruthy()
    const input = screen.getByLabelText('Cap in US dollars')
    fireEvent.change(input, { target: { value: '-3' } })
    expect(screen.getByText(/from 0 to 100,000 dollars/)).toBeTruthy()
    fireEvent.change(input, { target: { value: '75.5' } })
    fireEvent.click(screen.getByText('Save'))
    expect(setCap).toHaveBeenLastCalledWith(7550)
    fireEvent.change(input, { target: { value: '' } })
    fireEvent.click(screen.getByText('Save'))
    expect(setCap).toHaveBeenLastCalledWith(null)
  })
})
