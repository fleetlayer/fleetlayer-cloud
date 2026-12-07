// A failed payment on the organization page (sc-10760): its banner says by when to pay, and links whoever can pay to
// the billing page. The subscription's state is seeded (e2e/'s fake Stripe sends no events yet).
import { expect, test } from '@playwright/test'
import { paymentFailing } from './seed'

test('a failed payment shows on the organization page, with the date to pay by', async ({ page }) => {
  const res = await page.request.post('/auth/dev-login', { data: { email: 'pastdue@e2e.test' } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  await paymentFailing('pastdue')
  await page.goto('/pastdue')
  const banner = page.getByRole('alert', { name: 'Payment failed' })
  await expect(banner).toContainText('A payment for')
  await expect(banner).toContainText('to keep the Team plan.')
  await expect(page.getByText('Team, payment failed')).toBeVisible()
  // The date moves with the clock: masked, so two runs give the same pixels
  await page.waitForLoadState('networkidle')
  await page.screenshot({
    path: '../tmp/e2e/screenshots/org-payment-failing.png',
    fullPage: true,
    animations: 'disabled',
    caret: 'hide',
    mask: [banner.locator('time')],
  })
  await banner.getByRole('link', { name: 'Update the payment method' }).click()
  await expect(page).toHaveURL(/\/pastdue\/billing$/)
})
