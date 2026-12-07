// What a customer hears when something goes wrong with their account: the billing emails (the subscription ending,
// Stripe giving up on a payment, the trial ending and over). Staff review each one's copy on /staff/emails, which
// renders every email with sample data; the tests that send them for real are in app/tests (billing.rs,
// trial_notices.rs), until e2e/'s fake Postmark lets these read the sent ones.
import { expect, test, type Locator } from '@playwright/test'

/** A screenshot of one part of the page for VisualCI, named `<name>.png`, as `shot()` takes a whole page. */
async function shotOf(part: Locator, name: string) {
  await part.page().waitForLoadState('networkidle')
  await part.screenshot({ path: `../tmp/e2e/screenshots/${name}.png`, animations: 'disabled', caret: 'hide' })
}

test.describe('the billing emails, as staff review them', () => {
  test.beforeEach(async ({ page }) => {
    const res = await page.request.post('/auth/dev-login', { data: { email: 'staff@e2e.test' } })
    expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  })

  const emails = [
    { label: 'Subscription ended', subject: "Acme's Fleetlayer subscription has ended", name: 'email-subscription-ended' },
    { label: 'Payment stopped', subject: "We couldn't take payment for Acme on Fleetlayer", name: 'email-payment-stopped' },
    { label: 'Trial ending', subject: "Acme's Fleetlayer trial ends in 3 days", name: 'email-trial-ending' },
    { label: 'Trial over', subject: "Acme's Fleetlayer trial is over", name: 'email-trial-over' },
  ]

  test('each says what happened and what to do, and none can be turned off', async ({ page }) => {
    await page.goto('/staff/emails')
    for (const e of emails) {
      const preview = page.locator('section.email-preview').filter({ has: page.getByText(e.label, { exact: true }) })
      await expect(preview).toHaveCount(1)
      await expect(preview.getByText(`Subject: ${e.subject}`)).toBeVisible()
      // Billing problems reach the billing contact whatever their email choices
      await expect(preview.getByText('can be turned off')).toHaveCount(0)
      await expect(preview.frameLocator('iframe').getByRole('link', { name: /billing|plan/i })).toBeVisible()
      await shotOf(preview, e.name)
    }
  })
})
