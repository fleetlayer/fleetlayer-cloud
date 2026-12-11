// A failed payment on the organization page (sc-10760): its banner says by when to pay, and links whoever can pay to
// the billing page. The subscription's state is seeded here; billing-failures.spec.ts drives the same failures
// through the fake Stripe's events.
import { expect, test } from '@playwright/test'
import { paymentFailing } from './seed'
import { shot } from './shots'

test('a failed payment shows on the organization page, with the date to pay by', async ({ page }) => {
  const res = await page.request.post('/auth/dev-login', { data: { email: 'pastdue@e2e.test' } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  await paymentFailing('pastdue')
  await page.goto('/pastdue')
  const banner = page.getByRole('alert', { name: 'Payment failed' })
  await expect(banner).toContainText('A payment for')
  await expect(banner).toContainText('to keep the Fleetlayer Cloud plan.')
  await expect(page.getByText('Fleetlayer Cloud, payment failed')).toBeVisible()
  // The date moves with the clock: masked by shot(), which also swaps its text for a fixed one, since a date of
  // another width moved the rest of the line under a bare mask
  await shot(page, 'org-payment-failing', [banner.locator('time')])
  await banner.getByRole('link', { name: 'Update the payment method' }).click()
  await expect(page).toHaveURL(/\/pastdue\/billing$/)
})
