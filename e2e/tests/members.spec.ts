// An organization's members page (sc-10760): only the billing owner hands the billing on, nobody else changes their
// role, and anyone else leaves on their own. scripts/ci/e2e seeds `owner`: Grace Owner (its creator, so its billing
// owner) and Ada Member, a second admin.
import { expect, test } from '@playwright/test'
import { shot } from './shots'

test('the billing owner hands the billing on, then leaves', async ({ page }) => {
  const res = await page.request.post('/auth/dev-login', { data: { email: 'owner@e2e.test' } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  await page.goto('/owner')
  const row = (name: string) => page.getByRole('row').filter({ hasText: name })
  await expect(row('Grace Owner').getByText('Billing owner').first()).toBeVisible()
  // The billing owner can't leave until someone else has it
  await expect(row('Grace Owner').getByRole('button', { name: 'Leave' })).toHaveCount(0)
  await expect(row('Ada Member').getByRole('button', { name: 'Make billing owner' })).toBeVisible()
  await shot(page, 'members-billing-owner')

  await row('Ada Member').getByRole('button', { name: 'Make billing owner' }).click()
  await expect(row('Ada Member').getByRole('button', { name: 'Make billing owner' })).toHaveCount(0)
  // Ada's role is hers now, until she hands it on
  await expect(page.getByLabel('Role for Ada Member')).toHaveCount(0)
  await row('Grace Owner').getByRole('button', { name: 'Leave' }).click()
  await expect(row('Grace Owner').getByRole('button', { name: 'Stay' })).toBeVisible()
  await shot(page, 'members-leave-confirm')
  await row('Grace Owner').getByRole('button', { name: 'Leave' }).click()
  await expect(page).not.toHaveURL(/\/owner$/)
})
