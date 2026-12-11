// Who manages what in one organization (app/src/auth/billing_owner.rs, app/src/plane_setup.rs): its owner and any admin
// manage billing (the spending cap, the billing email, subscribing), a member sees the plan and nothing to change, and
// only the admin who asked for a plane gets its setup code. The billing email takes Stripe's failure in place of the
// owner, against the fake Stripe. Bella, Ari and Mona are no one else's: no other spec uses their addresses.
import { type Page, expect, test } from '@playwright/test'
import { emailTo, emailsTo } from './mail'
import { endTrial, sql, stripeIds } from './seed'
import { signedIn } from './session'
import { shot } from './shots'
import { declining, renew } from './stripe'

test.describe.configure({ mode: 'serial' })

const org = 'bella'
let bella: Page
let ari: Page
let mona: Page

/** Make `email` a member of Bella's organization with `role`, as accepting an invitation would. */
async function join(email: string, role: 'admin' | 'member') {
  await sql(
    `INSERT INTO memberships (organization_id, user_id, role, source, created_at, updated_at)
     SELECT o.id, u.id, $3, 'invite', now(), now() FROM organizations o, users u WHERE o.slug = $1 AND u.email = $2`,
    [org, email, role],
  )
}

test.beforeAll(async ({ browser }) => {
  bella = await signedIn(browser, 'bella@e2e.test')
  ari = await signedIn(browser, 'ari@e2e.test')
  mona = await signedIn(browser, 'mona@e2e.test')
  await join('ari@e2e.test', 'admin')
  await join('mona@e2e.test', 'member')
  // A plane Bella asked for, running and waiting for its owner's root
  await sql(
    `INSERT INTO planes (pid, organization_id, name, region, state, waiting_for_owner, created_by, sent_at)
     SELECT gen_random_uuid(), o.id, 'bella-hq', 'eu', 'ready', true, u.id, now()
     FROM organizations o, users u WHERE o.slug = $1 AND u.email = 'bella@e2e.test'`,
    [org],
  )
})

const sameOrigin = { 'sec-fetch-site': 'same-origin', accept: 'application/json' }
const card = (page: Page) => page.getByRole('region', { name: 'Control plane' })

test('a member sees the plan and nothing to change: no payment tabs, cap or billing email, and Subscribe says who can', async () => {
  await mona.goto(`/${org}/billing`)
  await expect(mona.getByRole('heading', { name: 'Billing', level: 1 })).toBeVisible()
  const tabs = mona.getByRole('navigation', { name: 'Billing sections' })
  await expect(tabs.getByRole('link')).toHaveText(['Plan'])
  await expect(mona.getByText('Spending cap')).toHaveCount(0)
  await expect(mona.getByLabel('Billing email', { exact: true })).toHaveCount(0)
  await expect(mona.locator('.plans').getByRole('button', { name: 'Subscribe' })).toBeDisabled()
  await expect(mona.getByText('Only admins and the billing owner can subscribe.')).toBeVisible()
  // The trial's end comes from today's date: masked, so the shot doesn't change day to day
  await shot(mona, 'billing-member', [mona.getByText(/^Ends /), mona.getByText(/first charge comes when the trial ends/)])
  // Nor does the API hand a member what the page leaves out, or take a change
  const shown = await (await mona.request.get(`/api/ui/orgs/${org}`, { headers: sameOrigin })).json()
  expect([shown.spending, shown.billing_email, shown.can_manage_billing]).toEqual([null, null, false])
  const put = await mona.request.put(`/api/ui/orgs/${org}/billing-email`, {
    data: { billing_email: 'mona@e2e.test' },
    headers: sameOrigin,
  })
  expect(put.status()).toBe(403)
  const checkout = await mona.request.post(`/api/ui/orgs/${org}/billing/checkout`, { headers: sameOrigin })
  expect(checkout.status()).toBe(403)
})

test('only the admin who asked for a plane gets its setup code: another admin and a member are told who can', async () => {
  await bella.goto(`/${org}`)
  await expect(card(bella).getByRole('button', { name: 'Get a setup code' })).toBeVisible()

  await ari.goto(`/${org}`)
  await expect(card(ari)).toContainText(/waits for bella, who asked for it, to set it up: only they can get its setup code/)
  await expect(card(ari).getByRole('button', { name: 'Get a setup code' })).toHaveCount(0)
  await mona.goto(`/${org}`)
  await expect(card(mona)).toContainText('It’s running and waits to be set up by an admin of the organization.')

  const [plane] = await sql<{ pid: string }>("SELECT pid::text AS pid FROM planes WHERE name = 'bella-hq'")
  for (const page of [ari, mona]) {
    const res = await page.request.post(`/api/ui/orgs/${org}/planes/${plane.pid}/setup-code`, { headers: sameOrigin })
    expect(res.status()).toBe(403)
  }
})

test('an admin who isn’t the billing owner sets the spending cap, and a cap out of range isn’t taken', async () => {
  await ari.goto(`/${org}/billing`)
  const cap = ari.getByLabel('Cap in US dollars')
  const save = ari.locator('form').filter({ has: cap }).getByRole('button', { name: 'Save' })
  await expect(ari.getByText(/used this month, no cap/)).toBeVisible()
  await cap.fill('200000')
  await expect(ari.getByText('Enter an amount from 0 to 100,000 dollars, or leave it empty for no cap.')).toBeVisible()
  await expect(save).toBeDisabled()
  await cap.fill('25')
  await save.click()
  await expect(ari.getByText(/used this month of a \$25 cap/)).toBeVisible()
  // Bella, the billing owner, sees the same cap; empty takes it away
  await bella.goto(`/${org}/billing`)
  await expect(bella.getByText(/of a \$25 cap/)).toBeVisible()
  await bella.getByLabel('Cap in US dollars').fill('')
  await bella.locator('form').filter({ has: bella.getByLabel('Cap in US dollars') }).getByRole('button', { name: 'Save' }).click()
  await expect(bella.getByText(/used this month, no cap/)).toBeVisible()
})

test('the billing email takes Stripe’s failure in place of the billing owner', async () => {
  await endTrial(org)
  await bella.goto(`/${org}/billing`)
  await bella.locator('.plans').getByRole('button', { name: 'Subscribe' }).click()
  await bella.getByRole('button', { name: 'Pay with card 4242' }).click()
  await expect(bella).toHaveURL(new RegExp(`/${org}/billing\\?checkout=success$`))

  const field = bella.getByLabel('Billing email', { exact: true })
  await field.fill('accounts-bella@e2e.test')
  await bella.locator('form').filter({ has: field }).getByRole('button', { name: 'Save' }).click()
  await bella.reload()
  await expect(bella.getByLabel('Billing email', { exact: true })).toHaveValue('accounts-bella@e2e.test')

  const ids = await stripeIds(org)
  await declining(ids.customer)
  await renew(ids.subscription, true)
  await emailTo('accounts-bella@e2e.test', "We couldn't take payment for bella on Fleetlayer")
  expect(await emailsTo('bella@e2e.test', "We couldn't take payment")).toHaveLength(0)
})
