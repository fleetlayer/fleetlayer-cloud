// Billing after the trial, against the fake Stripe (e2e/fakes/stripe.mjs): an organization whose trial is over has no
// plan until it chooses one, and is charged at once; switching plans and adding storage packs are charged at once too,
// and a declined card refuses them with Stripe's message; a renewal whose card is declined puts it past due (shown on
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
/** The renewal date under the plan's name, counted from today. */
const renewal = () => [panel().locator('.muted').nth(1)]
const plan = (name: string) => page.getByRole('listitem').filter({ hasText: name })

async function billing() {
  await page.goto(`/${org}/billing`)
  await expect(page.getByRole('heading', { name: 'Billing', level: 1 })).toBeVisible()
}

test('after the trial there is no plan until one is chosen, and the first month is charged at once', async () => {
  await billing()
  await expect(panel().getByText('No plan', { exact: true })).toBeVisible()
  await expect(panel()).toContainText('The trial is over. Choose a plan to keep going.')
  await expect(page.getByText('(none until there’s a plan)')).toBeVisible()
  await shot(page, 'billing-lapsed')

  await plan('Solo').getByRole('button', { name: 'Choose' }).click()
  await page.getByRole('button', { name: 'Pay with card 4242' }).click()
  await expect(page).toHaveURL(new RegExp(`/${org}/billing\\?checkout=success$`))
  await expect(panel().getByText('Solo', { exact: true })).toBeVisible()
  await expect(panel()).toContainText(/Renews /)
  ids = await stripeIds(org)

  await page.getByRole('link', { name: 'Invoices' }).click()
  await expect(page.getByRole('row').filter({ hasText: 'E2E-' }).first()).toContainText('$20')
  await page.getByRole('link', { name: 'Plan', exact: true }).click()
})

test('switching plans is charged at once, and a declined card refuses it', async () => {
  await plan('Team').getByRole('button', { name: 'Switch' }).click()
  await expect(page.getByText('The difference for the rest of this billing period is charged')).toBeVisible()
  await page.getByRole('button', { name: 'Switch to Team' }).click()
  await expect(panel().getByText('Team', { exact: true })).toBeVisible()
  await expect(plan('Team')).toContainText('current')
  await emailTo(owner, 'petra is now on the Team plan')

  await declining(ids.customer)
  await plan('Company').getByRole('button', { name: 'Switch' }).click()
  await page.getByRole('button', { name: 'Switch to Company' }).click()
  await expect(page.getByText('Your card was declined.')).toBeVisible()
  await expect(panel().getByText('Team', { exact: true })).toBeVisible()
  await shot(page, 'billing-switch-declined', renewal())
  // Turning back clears the refusal
  await page.getByRole('button', { name: 'Cancel', exact: true }).click()
  await expect(page.getByText('Your card was declined.')).toHaveCount(0)
})

test('storage packs are refused on a declined card, and added once it works', async () => {
  const packs = page.getByLabel('Storage packs')
  await packs.fill('2')
  const storage = page.locator('section').filter({ has: packs })
  await storage.getByRole('button', { name: 'Save' }).click()
  await expect(storage.getByText('Your card was declined.')).toBeVisible()
  await expect(page.getByText('50 GB', { exact: true })).toBeVisible()

  await declining(ids.customer, false)
  await storage.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByText('150 GB', { exact: true })).toBeVisible()
  await expect(page.getByText('(50 GB with the plan and 2 storage packs)')).toBeVisible()
})

test('a renewal on a declined card is past due, on the billing and organization pages, until one is paid', async () => {
  await declining(ids.customer)
  await renew(ids.subscription)
  await billing()
  // Stripe's invoice and subscription events each name the failure; the later one's words stay
  await expect(panel()).toContainText(/failed\. Update the card in Manage billing\./)
  await expect(panel().getByText('Team', { exact: true })).toBeVisible()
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

test('when Stripe gives up on a payment there is no plan, and when the subscription ends the plans are offered again', async () => {
  await declining(ids.customer)
  await renew(ids.subscription, true)
  await emailTo(owner, "We couldn't take payment for petra on Fleetlayer")
  await billing()
  await expect(panel().getByText('No plan', { exact: true })).toBeVisible()
  await expect(panel()).toContainText(/failed\. Update the card in Manage billing\./)
  await shot(page, 'billing-unpaid')

  await end(ids.subscription)
  await emailTo(owner, "petra's Fleetlayer subscription has ended")
  await billing()
  await expect(panel().getByText('No plan', { exact: true })).toBeVisible()
  await expect(plan('Solo').getByRole('button', { name: 'Choose' })).toBeEnabled()
})
