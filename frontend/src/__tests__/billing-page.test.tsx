import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { me, renderLive, serve, type Routes, type Sent } from './live'
import { billingDate } from '../lib/billing'
import { route } from './router-stub'
import type { BillingSummary, Org, PlansData } from '../api/types'

vi.mock('@tanstack/react-router', () => import('./router-stub'))

beforeEach(() => {
  route.params = { org: 'acme' }
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

const { BillingPage } = await import('../pages/BillingPage')

const base = '/api/ui/orgs/acme'
const plans: PlansData = {
  plans: [{ id: 'cloud', name: 'Fleetlayer Cloud', summary: 'Every feature.', price_cents: 2000, storage_gb: 10 }],
  trial_days: 14,
  beta: { percent_off: 50, months: 12 },
  prices_decided: true,
  stripe_enabled: true,
  storage_pack: { gb: 50, price_cents: 500 },
  max_storage_packs: 40,
}

function org(billing: Partial<BillingSummary> = {}, over: Partial<Org> = {}): Org {
  const summary = me().organizations[0]
  return {
    ...summary,
    billing: { ...summary.billing, ...billing },
    billing_email: null,
    can_manage_billing: true,
    spending: { cap_cents: null, this_month_cents: 0 },
    members: [],
    invitations: [],
    ...over,
  }
}

const team: Partial<BillingSummary> = {
  standing: 'active',
  plan: { id: 'cloud', name: 'Fleetlayer Cloud' },
  people: 3,
  seats: 3,
  renews_at: '2027-01-08T09:00:00Z',
  storage: { included_gb: 30, per_person_gb: 10, packs: 0, pack_gb: 50, total_gb: 30 },
}

function open(o: Org, tab: 'plan' | 'payment-methods' | 'invoices' = 'plan', routes: Routes = {}) {
  const sent = serve({ [`GET ${base}`]: o, 'GET /api/ui/billing/plans': plans, ...routes })
  renderLive(<BillingPage tab={tab} />)
  return sent
}

const mutations = (sent: Sent[]) => sent.filter((s) => s.method !== 'GET')
/** The plan's row. */
const plan = () => document.querySelector('.plan-list li') as HTMLElement
const jan1 = billingDate('2027-01-01T09:00:00Z')
const jan8 = billingDate('2027-01-08T09:00:00Z')

describe('the billing page’s plan tab', () => {
  it('shows the trial, its end and the plan per person with the beta’s price, with why subscribing failed', async () => {
    const sent = open(org({ trial_ends_at: '2027-01-01T09:00:00Z', people: 2 }), 'plan', {
      [`POST ${base}/billing/checkout`]: [502, { description: 'Stripe is unavailable.' }],
    })
    expect(await screen.findByText('Trial')).toBeTruthy()
    expect(screen.getByText(new RegExp(`Ends ${jan1}`))).toBeTruthy()
    expect(await screen.findByText('per person a month')).toBeTruthy()
    expect(plan().textContent).toContain('$20')
    expect(screen.getByText(/^2 people: \$40 a month\. Everyone in the organization counts/)).toBeTruthy()
    expect(screen.getByText(/50% off for the first 12 months, so \$10 per person a month/)).toBeTruthy()
    expect(screen.getByText(new RegExp(`the first charge comes when the trial ends, on ${jan1}`))).toBeTruthy()
    expect(screen.getByText('Storage packs can be added once the organization subscribes.')).toBeTruthy()

    fireEvent.click(within(plan()).getByRole('button', { name: 'Subscribe' }))
    expect(await screen.findByText('Stripe is unavailable.')).toBeTruthy()
    expect(mutations(sent)).toEqual([{ method: 'POST', path: `${base}/billing/checkout`, body: {} }])
  })

  it('shows a subscription’s seats, with no beta offer or Subscribe button', async () => {
    open(org({ ...team, people: 4 }))
    expect(await screen.findByText('current')).toBeTruthy()
    expect(screen.getByText(/^3 people: \$60 a month/)).toBeTruthy()
    expect(screen.queryByText(/50% off/)).toBeNull()
    expect(within(plan()).queryByRole('button', { name: 'Subscribe' })).toBeNull()
  })

  it('shows a beta subscriber what Stripe bills, and when the discount ends', async () => {
    open(org({ ...team, discount: { percent_off: 50, ends_at: '2027-12-08T09:00:00Z' } }))
    const ends = billingDate('2027-12-08T09:00:00Z')
    expect(
      await screen.findByText(new RegExp(`^3 people: \\$30 a month with 50% off until ${ends}, then \\$60\\.`)),
    ).toBeTruthy()
    expect(screen.getByText(/Nothing is charged when people join or leave/)).toBeTruthy()
  })

  it('says when the price isn’t decided', async () => {
    serve({
      [`GET ${base}`]: org(),
      'GET /api/ui/billing/plans': { ...plans, plans: [{ ...plans.plans[0], price_cents: null }] },
    })
    renderLive(<BillingPage tab="plan" />)
    expect(await screen.findByText('Price to come')).toBeTruthy()
    expect(screen.queryByText(/a month\./)).toBeNull()
  })

  it('says a lapsed organization has no plan, and a staff one is never billed', async () => {
    open(org({ standing: 'lapsed', billing_problem: 'The last payment failed.' }))
    expect(await screen.findByText('The trial is over. Subscribe to keep going.')).toBeTruthy()
    expect(screen.getByText('The last payment failed.')).toBeTruthy()
    expect(screen.getByText('(none until it subscribes)')).toBeTruthy()
    cleanup()

    open(org({ standing: 'staff' }))
    expect(await screen.findByText('DocSpring’s own organization, never billed.')).toBeTruthy()
    expect(await screen.findByText('The Staff plan has no price and no limits.')).toBeTruthy()
    expect(screen.queryByRole('heading', { name: /Storage/ })).toBeNull()
  })

  it('stops renewal after a confirming step, and starts it again', async () => {
    const sent = open(org(team), 'plan', {
      [`POST ${base}/billing/cancel`]: { cancel_at_period_end: true },
    })
    expect(await screen.findByText(`Renews ${jan8}.`)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Cancel renewal' }))
    expect(screen.getByText(`It runs to ${jan8}, then stops. Nothing is deleted.`)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Keep it' }))
    expect(screen.queryByText(/then stops/)).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Cancel renewal' }))
    fireEvent.click(screen.getByRole('button', { name: 'Stop renewal' }))
    await waitFor(() => expect(mutations(sent).map((s) => s.path)).toEqual([`${base}/billing/cancel`]))
    cleanup()

    const again = open(org({ ...team, cancel_at_period_end: true }), 'plan', {
      [`POST ${base}/billing/resume`]: [500, { description: 'Try again.' }],
    })
    expect(await screen.findByText(new RegExp(`Ends ${jan8}: it won’t renew`))).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Keep renewing' }))
    expect(await screen.findByText('Try again.')).toBeTruthy()
    expect(mutations(again).map((s) => s.path)).toEqual([`${base}/billing/resume`])
  })

  it('says where Manage billing failed, and saves the billing email', async () => {
    const sent = open(org(team, { billing_email: 'old@example.com' }), 'plan', {
      [`POST ${base}/billing/portal`]: [503, { description: 'The portal is down.' }],
      [`PUT ${base}/billing-email`]: [422, { description: 'That isn’t an email address.' }],
    })
    fireEvent.click(await screen.findByRole('button', { name: 'Manage billing' }))
    expect(await screen.findByText('The portal is down.')).toBeTruthy()

    const email = screen.getByLabelText('Billing email')
    const save = within(email.closest('form')!).getByRole('button', { name: 'Save' }) as HTMLButtonElement
    expect(save.disabled).toBe(true)
    fireEvent.change(email, { target: { value: ' billing@example.com ' } })
    fireEvent.click(save)
    expect(await screen.findByText('That isn’t an email address.')).toBeTruthy()
    expect(mutations(sent)[mutations(sent).length - 1]).toMatchObject({
      method: 'PUT',
      body: { billing_email: 'billing@example.com' },
    })
  })

  it('shows a member the plan without the controls', async () => {
    open(org({}, { role: 'member', can_manage_billing: false }))
    expect(await screen.findByText('Only admins and the billing owner can subscribe.')).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Manage billing' })).toBeNull()
    expect(screen.queryByRole('link', { name: 'Invoices' })).toBeNull()
    expect((within(plan()).getByRole('button') as HTMLButtonElement).disabled).toBe(true)
    expect(screen.queryByLabelText('Billing email')).toBeNull()
  })

  it('says when plans can’t be bought or couldn’t be loaded', async () => {
    serve({ [`GET ${base}`]: org(), 'GET /api/ui/billing/plans': { ...plans, stripe_enabled: false } })
    renderLive(<BillingPage tab="plan" />)
    expect(await screen.findByText('The plan can’t be bought here yet.')).toBeTruthy()
    cleanup()

    serve({ [`GET ${base}`]: org(), 'GET /api/ui/billing/plans': [500, { description: 'No plans today.' }] })
    renderLive(<BillingPage tab="plan" />)
    expect(await screen.findByText('No plans today.')).toBeTruthy()
  })
})

const card = (id: string, last4: string, isDefault: boolean) => ({
  id,
  type: 'card',
  brand: 'visa',
  last4,
  exp_month: 4,
  exp_year: 2031,
  default: isDefault,
})

describe('the payment methods tab', () => {
  it('lists the methods, makes one the default, and removes one after confirming', async () => {
    const sent = open(org(team), 'payment-methods', {
      [`GET ${base}/billing/payment-methods`]: {
        methods: [
          card('pm_1', '4242', true),
          card('pm_2', '1881', false),
          { ...card('pm_3', '', false), type: 'sepa_debit', brand: null, last4: null, exp_month: null },
        ],
      },
      [`POST ${base}/billing/payment-methods/pm_2/default`]: [204, undefined],
      [`DELETE ${base}/billing/payment-methods/pm_2`]: [409, { description: 'That’s the only card.' }],
      [`POST ${base}/billing/payment-methods/setup`]: [500, { description: 'Stripe is unavailable.' }],
    })
    const first = (await screen.findByText(/Visa •••• 4242/)).closest('tr')!
    expect(within(first).getByText('default')).toBeTruthy()
    expect(first.textContent).toContain('04/31')
    expect(screen.getByText('sepa debit')).toBeTruthy()

    const second = screen.getByText(/Visa •••• 1881/).closest('tr')!
    fireEvent.click(within(second).getByRole('button', { name: 'Make default' }))
    fireEvent.click(within(second).getByRole('button', { name: 'Remove' }))
    fireEvent.click(within(second).getByRole('button', { name: 'Cancel' }))
    fireEvent.click(within(second).getByRole('button', { name: 'Remove' }))
    fireEvent.click(within(second).getAllByRole('button', { name: 'Remove' })[0])
    expect(await screen.findByText('That’s the only card.')).toBeTruthy()

    fireEvent.click(screen.getByRole('button', { name: 'Add payment method' }))
    expect(await screen.findByText('Stripe is unavailable.')).toBeTruthy()
    expect(mutations(sent).map((s) => `${s.method} ${s.path.replace(base, '')}`)).toEqual([
      'POST /billing/payment-methods/pm_2/default',
      'DELETE /billing/payment-methods/pm_2',
      'POST /billing/payment-methods/setup',
    ])
  })

  it('says when there are none', async () => {
    open(org(team), 'payment-methods', { [`GET ${base}/billing/payment-methods`]: { methods: [] } })
    expect(await screen.findByText('No payment methods.')).toBeTruthy()
  })
})

const invoice = (id: string, status: string, url: string | null) => ({
  id,
  number: `E2E-${id}`,
  created: 1_798_000_000,
  description: '3 × Fleetlayer Cloud',
  total: 5000,
  currency: 'usd',
  status,
  pdf: `https://stripe.test/${id}.pdf`,
  url,
})

describe('the invoices tab', () => {
  it('lists invoices with a Pay link on an open one, and loads more', async () => {
    const sent = open(org(team), 'invoices', {
      [`GET ${base}/billing/invoices`]: {
        invoices: [
          invoice('in_2', 'open', 'https://stripe.test/pay'),
          invoice('in_1', 'paid', 'https://stripe.test/1'),
        ],
        has_more: true,
      },
      [`GET ${base}/billing/invoices?after=in_1`]: { invoices: [invoice('in_0', 'void', null)], has_more: false },
    })
    const open2 = (await screen.findByText('E2E-in_2')).closest('tr')!
    expect(within(open2).getByRole('link', { name: 'Pay' }).getAttribute('href')).toBe('https://stripe.test/pay')
    expect(within(open2).queryByRole('link', { name: 'View' })).toBeNull()
    expect(open2.textContent).toContain('$50')
    expect(within(screen.getByText('E2E-in_1').closest('tr')!).getByRole('link', { name: 'View' })).toBeTruthy()

    fireEvent.click(screen.getByRole('button', { name: 'More' }))
    expect(await screen.findByText('E2E-in_0')).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'More' })).toBeNull()
    expect(sent.some((s) => s.path.endsWith('?after=in_1'))).toBe(true)
  })

  it('says when there are none yet', async () => {
    open(org(team), 'invoices', { [`GET ${base}/billing/invoices`]: { invoices: [], has_more: false } })
    expect(await screen.findByText('No invoices yet.')).toBeTruthy()
  })
})
