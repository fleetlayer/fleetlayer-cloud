// An admin deletes an organization (sc-10770's first part): its slug typed again; someone's own organization says why
// it can't go.
import { expect, test } from '@playwright/test'
import { sql } from './seed'
import { shot } from './shots'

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
