// Billing after the trial, against the fake Stripe (e2e/fakes/stripe.mjs): an organization whose trial is over has no
// plan until it subscribes, and is charged at once (at the beta's half price); adding storage packs is charged at once
// too, and a declined card refuses it with Stripe's message; a renewal whose card is declined puts it past due (shown on
// the billing and organization pages) until a renewal is paid; renewal is stopped and started again; and when Stripe
// gives up on a payment, then the subscription ends, the organization has no plan, and the billing owner hears each.
import { type Page, expect, test } from '@playwright/test'
import { emailTo } from './mail'
import { endTrial, stripeIds } from './seed'
import { shot } from './shots'
import { declining, end, renew } from './stripe'

const owner = 'petra@e2e.test'
const org = 'petra'

test.describe.configure({ mode: 'serial' })

let page: Page
let ids: { customer: string; subscription: string }

test.beforeAll(async ({ browser }) => {
  page = await (await browser.newContext()).newPage()
  const res = await page.request.post('/auth/dev-login', { data: { email: owner } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  await endTrial(org)
})

const panel = () => page.locator('.usage-panel')
/** The renewal date under the plan's name, and the beta discount's end, both counted from today. */
const renewal = () => [panel().locator('.muted').nth(1), page.locator('.plans .hint').filter({ hasText: /off until/ })]
const subscribeButton = () => page.locator('.plans').getByRole('button', { name: 'Subscribe' })

async function billing() {
  await page.goto(`/${org}/billing`)
  await expect(page.getByRole('heading', { name: 'Billing', level: 1 })).toBeVisible()
}

test('after the trial there is no plan until it subscribes, and the first month is charged at once', async () => {
  await billing()
  await expect(panel().getByText('No plan', { exact: true })).toBeVisible()
  await expect(panel()).toContainText('The trial is over. Subscribe to keep going.')
  await expect(page.getByText('(none until it subscribes)')).toBeVisible()
  await shot(page, 'billing-lapsed')

  await subscribeButton().click()
  await page.getByRole('button', { name: 'Pay with card 4242' }).click()
  await expect(page).toHaveURL(new RegExp(`/${org}/billing\\?checkout=success$`))
  await expect(panel().getByText('Fleetlayer Cloud', { exact: true })).toBeVisible()
  await expect(panel()).toContainText(/Renews /)
  ids = await stripeIds(org)

  // One person, at the beta's half price
  await page.getByRole('link', { name: 'Invoices' }).click()
  await expect(page.getByRole('row').filter({ hasText: 'E2E-' }).first()).toContainText('$10')
  await page.getByRole('link', { name: 'Plan', exact: true }).click()
})

test('storage packs are refused on a declined card, and added once it works', async () => {
  await declining(ids.customer)
  const packs = page.getByLabel('Storage packs')
  await packs.fill('2')
  const storage = page.locator('section').filter({ has: packs })
  await storage.getByRole('button', { name: 'Save' }).click()
  await expect(storage.getByText('Your card was declined.')).toBeVisible()
  await expect(page.getByText('10 GB', { exact: true })).toBeVisible()
  await shot(page, 'billing-storage-declined', renewal())

  await declining(ids.customer, false)
  await storage.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByText('110 GB', { exact: true })).toBeVisible()
  await expect(page.getByText('(10 GB for its people and 2 storage packs)')).toBeVisible()
})

test('a renewal on a declined card is past due, on the billing and organization pages, until one is paid', async () => {
  await declining(ids.customer)
  await renew(ids.subscription)
  await billing()
  // Stripe's invoice and subscription events each name the failure; the later one's words stay
  await expect(panel()).toContainText(/failed\. Update the card in Manage billing\./)
  await expect(panel().getByText('Fleetlayer Cloud', { exact: true })).toBeVisible()
  await shot(page, 'billing-past-due', renewal())

  await page.goto(`/${org}`)
  await expect(page.getByRole('alert', { name: 'Payment failed' })).toBeVisible()

  await declining(ids.customer, false)
  await renew(ids.subscription)
  await billing()
  await expect(panel()).not.toContainText('failed')
  await page.goto(`/${org}`)
  await expect(page.getByRole('alert', { name: 'Payment failed' })).toHaveCount(0)
})

test('renewal is stopped, with a step to confirm, and started again', async () => {
  await billing()
  await panel().getByRole('button', { name: 'Cancel renewal' }).click()
  await expect(panel()).toContainText(/It runs to .+, then stops\. Nothing is deleted\./)
  await panel().getByRole('button', { name: 'Stop renewal' }).click()
  await expect(panel()).toContainText(/Ends .+: it won’t renew, and nothing more is charged\./)
  await shot(page, 'billing-renewal-stopped', renewal())

  await panel().getByRole('button', { name: 'Keep renewing' }).click()
  await expect(panel()).toContainText(/Renews /)
  await expect(panel().getByRole('button', { name: 'Cancel renewal' })).toBeVisible()
})

test('when Stripe gives up on a payment there is no plan, and when the subscription ends the plan is offered again', async () => {
  await declining(ids.customer)
  await renew(ids.subscription, true)
  await emailTo(owner, "We couldn't take payment for petra on Fleetlayer")
  await billing()
  await expect(panel().getByText('No plan', { exact: true })).toBeVisible()
  // The subscription is still live in Stripe: paying its open invoice brings the plan back, and a second isn't offered
  await expect(panel()).toContainText('A payment wasn’t made in time, so the plan has stopped.')
  await expect(panel().getByRole('link', { name: 'Invoices' })).toBeVisible()
  await expect(subscribeButton()).toHaveCount(0)
  // Its two storage packs stay on the unpaid subscription, so they come back with the plan
  await expect(page.getByText('(none until the open invoice is paid, when its 2 storage packs come back)')).toBeVisible()
  await expect(page.getByText('Storage packs can be added once the organization subscribes.')).toHaveCount(0)
  await shot(page, 'billing-unpaid')

  await end(ids.subscription)
  await emailTo(owner, "petra's Fleetlayer subscription has ended")
  await billing()
  await expect(panel().getByText('No plan', { exact: true })).toBeVisible()
  await expect(panel()).toContainText('The subscription has ended. Subscribe to keep going.')
  await expect(subscribeButton()).toBeEnabled()
})
