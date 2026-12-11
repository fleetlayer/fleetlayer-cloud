// An admin deletes an organization (sc-10770's first part): its slug typed again; someone's own organization says why
// it can't go.
import { expect, test } from '@playwright/test'
import { emailTo } from './mail'
import { endTrial, sql, stripeIds } from './seed'
import { shot } from './shots'
import { checkoutsFor, stripe } from './stripe'

test('an admin deletes an organization they made, and their own one says why it stays', async ({ page }) => {
  const res = await page.request.post('/auth/dev-login', { data: { email: 'deleter@e2e.test' } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  const made = await page.request.post('/api/ui/orgs', {
    data: { slug: 'doomed', name: 'Doomed' },
    headers: { 'sec-fetch-site': 'same-origin' },
  })
  expect(made.ok(), `creating answered ${made.status()}`).toBeTruthy()

  await page.goto('/deleter')
  await expect(page.getByRole('heading', { name: /^Delete / })).toBeVisible()
  await expect(page.getByText(/can.t be deleted: it.s someone.s own organization/)).toBeVisible()

  await page.goto('/doomed')
  const button = page.getByRole('button', { name: 'Delete organization' })
  await expect(button).toBeDisabled()
  await page.getByLabel('Type doomed to confirm').fill('doomed')
  await expect(button).toBeEnabled()
  await shot(page, 'org-delete')
  await button.click()
  await expect(page).not.toHaveURL(/\/doomed$/)
  expect((await page.request.get('/api/ui/orgs/doomed')).status()).toBe(404)
})

test('deleting an organization with a subscription says it ends at once, with no refund', async ({ page }) => {
  const res = await page.request.post('/auth/dev-login', { data: { email: 'subscriber@e2e.test' } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  const made = await page.request.post('/api/ui/orgs', {
    data: { slug: 'paying', name: 'Paying' },
    headers: { 'sec-fetch-site': 'same-origin' },
  })
  expect(made.ok(), `creating answered ${made.status()}`).toBeTruthy()
  await sql(
    `UPDATE organizations SET stripe_subscription_id = 'sub_e2e', subscription_status = 'active', plan = 'cloud',
       current_period_end = '2027-01-15T00:00:00Z' WHERE slug = 'paying'`,
  )

  await page.goto('/paying')
  await expect(page.getByRole('note')).toContainText('Its Fleetlayer Cloud subscription ends at once, with no refund')
  await page.getByLabel('Type paying to confirm').fill('paying')
  await shot(page, 'org-delete-subscription')

  // Another admin is told only the billing owner can end it
  const other = await page.request.post('/auth/dev-login', { data: { email: 'co-admin@e2e.test' } })
  expect(other.ok(), `dev-login answered ${other.status()}`).toBeTruthy()
  await sql(
    `INSERT INTO memberships (organization_id, user_id, role, source, created_at, updated_at)
     SELECT o.id, u.id, 'admin', 'invite', now(), now() FROM organizations o, users u
     WHERE o.slug = 'paying' AND u.email = 'co-admin@e2e.test'`,
  )
  await page.goto('/paying')
  await expect(page.getByText(/only its billing owner \(subscriber\) can delete it/)).toBeVisible()
  await shot(page, 'org-delete-subscription-not-owner')
})

test('deleting a subscribed organization ends its subscription at once, expires an open Checkout, and sends the receipt', async ({
  page,
}) => {
  const res = await page.request.post('/auth/dev-login', { data: { email: 'quill@e2e.test' } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  const made = await page.request.post('/api/ui/orgs', {
    data: { slug: 'ledger', name: 'Ledger' },
    headers: { 'sec-fetch-site': 'same-origin' },
  })
  expect(made.ok(), `creating answered ${made.status()}`).toBeTruthy()
  await endTrial('ledger')

  // A Checkout turned back from stays open in Stripe; the second is paid
  await page.goto('/ledger/billing')
  const subscribe = page.locator('.plans').getByRole('button', { name: 'Subscribe' })
  await subscribe.click()
  await page.getByRole('button', { name: 'Cancel' }).click()
  await subscribe.click()
  await page.getByRole('button', { name: 'Pay with card 4242' }).click()
  await expect(page.locator('.usage-panel').getByText('Fleetlayer Cloud', { exact: true })).toBeVisible()
  const ids = await stripeIds('ledger')
  expect((await checkoutsFor(ids.customer)).map((c) => c.status).sort()).toEqual(['complete', 'open'])

  await page.goto('/ledger')
  await page.getByLabel('Type ledger to confirm').fill('ledger')
  await page.getByRole('button', { name: 'Delete organization' }).click()
  await expect(page).not.toHaveURL(/\/ledger$/)

  const after = await stripe()
  // Ended at once with no proration and no final invoice, so nothing is credited for the rest of the period
  expect(after.cancellations.filter((c) => c.subscription === ids.subscription)).toEqual([
    {
      subscription: ids.subscription,
      prorate: 'false',
      invoice_now: 'false',
      comment: 'Fleetlayer: ended because its organization was deleted',
    },
  ])
  expect(after.subscriptions.find((s) => s.id === ids.subscription)?.status).toBe('canceled')
  expect((await checkoutsFor(ids.customer)).map((c) => c.status).sort()).toEqual(['complete', 'expired'])
  // Its deleted event reached the app after the organization went: not refunded, as it ended with its organization
  expect(after.refunds).toEqual([])
  const receipt = await emailTo('quill@e2e.test', "Ledger's Fleetlayer Cloud subscription has ended")
  expect(receipt.text).toContain("You won't be charged again. The rest of the period isn't refunded.")
})
