// A failed renewal through to the lapse and back, driven through the fake Stripe (e2e/fakes/stripe.mjs): the renewal
// is declined and the organization is past due, with a date to pay by. Fourteen days on it has no plan, and the
// billing page says to pay the open invoice rather than offering a second subscription. Paying it on Stripe's invoice
// page, declined and then with a card that works, brings the plan back. Time can't pass in a test, so the one step
// that's set by hand is the failure's start, moved back 14 days (FLEETLAYER_PAST_DUE_DAYS).
import { type Page, expect, test } from '@playwright/test'
import { endTrial, sql, stripeIds } from './seed'
import { shot } from './shots'
import { declining, renew, stripe } from './stripe'

const owner = 'lena@e2e.test'
const org = 'lena'

test.describe.configure({ mode: 'serial' })

let page: Page
let ids: { customer: string; subscription: string }

const panel = () => page.locator('.usage-panel')
const subscribeButton = () => page.locator('.plans').getByRole('button', { name: 'Subscribe' })

async function billing() {
  await page.goto(`/${org}/billing`)
  await expect(page.getByRole('heading', { name: 'Billing', level: 1 })).toBeVisible()
}

test.beforeAll(async ({ browser }) => {
  page = await (await browser.newContext()).newPage()
  const res = await page.request.post('/auth/dev-login', { data: { email: owner } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  await endTrial(org)
  await billing()
  await subscribeButton().click()
  await page.getByRole('button', { name: 'Pay with card 4242' }).click()
  await expect(panel().getByText('Fleetlayer Cloud', { exact: true })).toBeVisible()
  ids = await stripeIds(org)
})

test('a declined renewal is past due, and 14 days on the organization has no plan until the invoice is paid', async () => {
  await declining(ids.customer)
  await renew(ids.subscription)
  await page.goto(`/${org}`)
  await expect(page.getByRole('alert', { name: 'Payment failed' })).toContainText('Pay by')

  await sql("UPDATE organizations SET payment_failing_since = now() - interval '14 days' WHERE slug = $1", [org])
  await billing()
  await expect(panel().getByText('No plan', { exact: true })).toBeVisible()
  await expect(panel()).toContainText('A payment wasn’t made in time, so the plan has stopped.')
  await expect(subscribeButton()).toHaveCount(0)
  await shot(page, 'billing-lapsed-unpaid')
  // Lapsed, it can't start paid things: the organization page's banner is gone, and the standing says so
  await page.goto(`/${org}`)
  await expect(page.getByRole('alert', { name: 'Payment failed' })).toHaveCount(0)
  const api = { headers: { accept: 'application/json', 'sec-fetch-site': 'same-origin' } }
  const summary = await (await page.request.get(`/api/ui/orgs/${org}`, api)).json()
  expect(summary.billing.standing).toBe('lapsed')
  expect(summary.billing.lapsed).toBe('unpaid')
})

test('paying the open invoice on Stripe’s page, once the card works, brings the plan back', async () => {
  await billing()
  await panel().getByRole('link', { name: 'Invoices' }).click()
  const open = page.getByRole('row').filter({ hasText: 'open' })
  await expect(open).toHaveCount(1)
  await open.getByRole('link', { name: 'Pay' }).click()
  await expect(page.getByRole('heading', { name: /^Invoice E2E-/ })).toBeVisible()
  const pay = page.getByRole('button', { name: /^Pay \$[\d.]+ with card 4242$/ })

  await pay.click()
  await expect(page.getByRole('alert')).toHaveText('Your card was declined.')
  await declining(ids.customer, false)
  await pay.click()
  await expect(page.getByText('Invoice paid.')).toBeVisible()

  await billing()
  await expect(panel().getByText('Fleetlayer Cloud', { exact: true })).toBeVisible()
  await expect(panel()).not.toContainText('failed')
  await expect(panel()).not.toContainText('made in time')
  await page.goto(`/${org}`)
  await expect(page.getByRole('alert', { name: 'Payment failed' })).toHaveCount(0)
  const [row] = await sql<{ since: Date | null }>('SELECT payment_failing_since AS since FROM organizations WHERE slug = $1', [org])
  expect(row?.since).toBeNull()
  expect((await stripe()).invoices.filter((i) => i.customer === ids.customer && i.status === 'open')).toHaveLength(0)
})
