// Billing (app/src/billing, the billing page's three tabs) against the fake Stripe (e2e/fakes/stripe.mjs), whose
// webhooks the app checks with its own signature check: the trial, subscribing through Checkout (turning back, a
// declined card, then paying, during the trial so the first charge waits for its end), the card on file, another card
// added and made the default before the first can go, the invoices, and Stripe's customer portal. A date counted
// from today is masked in the screenshots.
import { type Page, expect, test } from '@playwright/test'
import { sql } from './seed'
import { shot } from './shots'
import { checkoutsOf, subscriptionsOf } from './stripe'

const owner = 'billie@e2e.test'
const org = 'billie'

test.describe.configure({ mode: 'serial' })

let page: Page

test.beforeAll(async ({ browser }) => {
  page = await (await browser.newContext()).newPage()
  const res = await page.request.post('/auth/dev-login', { data: { email: owner } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
})

/** The standing panel's line under the plan's name: the trial's end or the renewal, a date counted from today. */
const dates = () => [
  page.locator('.usage-panel > .muted').nth(1),
  page.locator('.plans .hint').filter({ hasText: /trial ends|off until/ }),
]

async function subscribe() {
  await page.locator('.plans').getByRole('button', { name: 'Subscribe' }).click()
  await expect(page.getByRole('heading', { name: 'Fake Stripe Checkout' })).toBeVisible()
  await expect(page.getByText('Subscribe: fleetlayer_cloud_monthly')).toBeVisible()
}

test('a new organization is in its trial, with the one plan priced per person and the beta’s discount', async () => {
  await page.goto(`/${org}/billing`)
  await expect(page.getByRole('heading', { name: 'Billing', level: 1 })).toBeVisible()
  const panel = page.locator('.usage-panel')
  await expect(panel.getByText('Trial', { exact: true })).toBeVisible()
  await expect(panel).toContainText(/\(1[34] days left\)\. No card needed until you subscribe\./)
  const plans = page.locator('.plans')
  await expect(plans.getByRole('listitem')).toHaveCount(1)
  const row = plans.getByRole('listitem')
  await expect(row).toContainText('Fleetlayer Cloud')
  await expect(row).toContainText('$20per person a month')
  await expect(row).toContainText('10 GB of storage per person, shared by the organization.')
  await expect(row.getByRole('button', { name: 'Subscribe' })).toBeEnabled()
  await expect(plans).toContainText('1 person: $20 a month. Everyone in the organization counts, read-only members too')
  await expect(plans).toContainText('In the beta: 50% off for the first 12 months, so $10 per person a month.')
  await expect(page.getByText('(10 GB for its one person)')).toBeVisible()
  await expect(page.getByText('Storage packs can be added once the organization subscribes.')).toBeVisible()
  await shot(page, 'billing-trial', dates())
})

test('turning back from Checkout changes nothing', async () => {
  await subscribe()
  await page.getByRole('button', { name: 'Cancel' }).click()
  await expect(page).toHaveURL(new RegExp(`/${org}/billing\\?checkout=cancelled$`))
  await expect(page.locator('.usage-panel').getByText('Trial', { exact: true })).toBeVisible()
  const [{ id }] = await sql<{ id: number }>('SELECT id FROM organizations WHERE slug = $1', [org])
  expect(await subscriptionsOf(id)).toEqual([])
})

test('a declined card stays on Checkout; a good one subscribes, charged when the trial ends', async () => {
  await subscribe()
  await page.getByRole('button', { name: 'Pay with a declined card' }).click()
  await expect(page.getByRole('alert')).toHaveText('Your card was declined.')

  await page.getByRole('button', { name: 'Pay with card 4242' }).click()
  await expect(page).toHaveURL(new RegExp(`/${org}/billing\\?checkout=success$`))
  // The webhook names the plan; the page shows it once the app has it
  const panel = page.locator('.usage-panel')
  await expect(panel.getByText('Fleetlayer Cloud', { exact: true })).toBeVisible()
  await expect(panel).toContainText(/In the trial: first charged /)
  await expect(page.locator('.plans').getByRole('listitem')).toContainText('current')
  await expect(page.locator('.plans').getByRole('button', { name: 'Subscribe' })).toHaveCount(0)
  // What Stripe bills, with the beta's coupon, and that joining charges nothing now
  await expect(page.locator('.plans')).toContainText(/1 person: \$10 a month with 50% off until .+, then \$20\./)
  await expect(page.locator('.plans')).toContainText('Nothing is charged when people join or leave')
  await expect(page.getByText('10 GB', { exact: true })).toBeVisible()
  await expect(page.getByLabel('Storage packs')).toHaveValue('0')
  await expect(panel.getByRole('button', { name: 'Manage billing' })).toBeVisible()
  await shot(page, 'billing-subscribed', dates())

  // Stripe holds one subscription for it: the plan, a seat for its one person, in the trial, nothing charged, and
  // Checkout was asked for the beta's coupon
  const [{ id }] = await sql<{ id: number }>('SELECT id FROM organizations WHERE slug = $1', [org])
  const subs = await subscriptionsOf(id)
  expect(subs.map((s) => [s.status, s.items.data.map((i) => [i.price.lookup_key, i.quantity])])).toEqual([
    ['trialing', [['fleetlayer_cloud_monthly', 1]]],
  ])
  expect((await checkoutsOf(id)).map((c) => c.discounts)).toContainEqual([{ coupon: 'fleetlayer_beta' }])
})

test('the card from Checkout is on file; another is added and made the default, and only then can the first go', async () => {
  await page.getByRole('link', { name: 'Payment methods' }).click()
  await expect(page).toHaveURL(new RegExp(`/${org}/billing/payment-methods$`))
  const cards = page.getByRole('row')
  /** The "default" pill in a card's row (its "Make default" button says "default" too). */
  const pill = (row: typeof cards) => row.getByText('default', { exact: true })
  await expect(cards).toHaveCount(1)
  await expect(cards.first()).toContainText('Visa •••• 4242')
  await expect(pill(cards.first())).toBeVisible()
  await expect(cards.first()).toContainText('12/34')

  await page.getByRole('button', { name: 'Add payment method' }).click()
  await expect(page.getByText('Add a card')).toBeVisible()
  await page.getByRole('button', { name: 'Save card 1881' }).click()
  await expect(page).toHaveURL(new RegExp(`/${org}/billing/payment-methods\\?added=1$`))
  await expect(cards).toHaveCount(2)
  const added = cards.filter({ hasText: '•••• 1881' })
  const first = cards.filter({ hasText: '•••• 4242' })
  await expect(pill(first)).toBeVisible()
  await expect(pill(added)).toHaveCount(0)
  await shot(page, 'billing-payment-methods')

  // The subscription charges the default, so it can't go until another card is the default
  await first.getByRole('button', { name: 'Remove' }).click()
  await first.getByRole('button', { name: 'Remove' }).click()
  await expect(page.getByText('make another card the default first: the subscription charges this one')).toBeVisible()
  await expect(cards).toHaveCount(2)

  await added.getByRole('button', { name: 'Make default' }).click()
  await expect(pill(added)).toBeVisible()
  await expect(pill(first)).toHaveCount(0)
  await first.getByRole('button', { name: 'Remove' }).click()
  await first.getByRole('button', { name: 'Remove' }).click()
  await expect(cards).toHaveCount(1)
  await expect(cards.first()).toContainText('Visa •••• 1881')
})

test('the invoices list what Stripe billed, and Manage billing opens Stripe’s portal and comes back', async () => {
  await page.getByRole('link', { name: 'Invoices' }).click()
  await expect(page).toHaveURL(new RegExp(`/${org}/billing/invoices$`))
  const invoice = page.getByRole('row').filter({ hasText: 'E2E-' })
  await expect(invoice).toHaveCount(1)
  await expect(invoice).toContainText('$0')
  await expect(invoice).toContainText('paid')
  await expect(invoice.getByRole('link', { name: 'View' })).toBeVisible()
  await expect(invoice.getByRole('link', { name: 'PDF' })).toBeVisible()
  // The date, and the number, which counts every invoice the fake Stripe made in earlier specs
  await shot(page, 'billing-invoices', [invoice.locator('td').nth(0), invoice.locator('td').nth(1)])

  await page.getByRole('link', { name: 'Plan', exact: true }).click()
  await page.getByRole('button', { name: 'Manage billing' }).click()
  await expect(page.getByRole('heading', { name: 'Fake Stripe customer portal' })).toBeVisible()
  await page.getByRole('link', { name: 'Return to Fleetlayer' }).click()
  await expect(page).toHaveURL(new RegExp(`/${org}/billing$`))
})
