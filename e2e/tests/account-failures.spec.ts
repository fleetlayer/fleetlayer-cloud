// What a customer hears when something goes wrong with their account: the billing emails (the subscription ending,
// Stripe giving up on a payment, the trial ending and over, and a lapsed organization's plane stopping). Staff review
// each one's copy on /staff/emails, which renders every email with sample data; the tests that send them for real are
// in app/tests (billing.rs, trial_notices.rs, plane_lapses.rs), until e2e/'s fake Postmark lets these read the sent ones.
import { expect, test, type Locator } from '@playwright/test'
import { shot } from './shots'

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
    // sc-10756: a lapsed organization's hosted plane
    { label: 'Plane stops soon', subject: "Acme's hosted plane stops on 14 December 2026", name: 'email-plane-lapsing' },
    { label: 'Plane suspended', subject: "Acme's hosted plane is suspended", name: 'email-plane-suspended' },
    {
      label: 'Plane deleted soon',
      subject: "Acme's hosted plane will be deleted on 13 January 2027",
      name: 'email-plane-deletion-soon',
    },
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

  // A plane that failed on our side, and staff handing the billing on (sc-10760): what happened and that support knows
  test('a failed plane and a billing owner changed by staff say what happened', async ({ page }) => {
    await page.goto('/staff/emails')
    for (const e of [
      { label: 'Plane failed', subject: "Acme's hosted plane has a problem", text: /team has been alerted/, name: 'email-plane-failed' },
      {
        label: 'Billing owner changed by staff',
        subject: 'Grace Hopper is now the billing owner of Acme',
        text: /support@fleetlayer\.ai/,
        name: 'email-billing-owner-changed',
      },
    ]) {
      const preview = page.locator('section.email-preview').filter({ has: page.getByText(e.label, { exact: true }) })
      await expect(preview.getByText(`Subject: ${e.subject}`)).toBeVisible()
      await expect(preview.getByText('can be turned off')).toHaveCount(0)
      await expect(preview.frameLocator('iframe').getByText(e.text).first()).toBeVisible()
      await shotOf(preview, e.name)
    }
  })

  // sc-10760: a sign-in linked to an account by its address tells the owner, in case it wasn't them
  test('a new sign-in linked to an account tells its owner', async ({ page }) => {
    await page.goto('/staff/emails')
    const preview = page.locator('section.email-preview').filter({ has: page.getByText('Sign-in added', { exact: true }) })
    await expect(preview.getByText('Subject: GitHub sign-in added to your Fleetlayer account')).toBeVisible()
    await expect(preview.getByText('can be turned off')).toHaveCount(0)
    await expect(preview.frameLocator('iframe').getByText(/support@fleetlayer\.ai/)).toBeVisible()
    await shotOf(preview, 'email-identity-linked')
  })
})

test.describe('inviting someone who is already in the organization', () => {
  const admin = 'already@e2e.test'

  test.beforeEach(async ({ page }) => {
    const res = await page.request.post('/auth/dev-login', { data: { email: admin } })
    expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  })

  // sc-10757: an invitation to someone who holds the role already would change nothing, and another admin's resend
  // could revive it later, so the form refuses it and says why.
  test('is refused with the reason', async ({ page }) => {
    const me = await (await page.request.get('/api/ui/me')).json()
    const slug: string = me.organizations[0].slug
    await page.goto(`/${slug}`)
    await page.getByLabel('Email address or GitHub login').fill(admin)
    await page.getByLabel('Role').selectOption('admin')
    await page.getByRole('button', { name: 'Invite', exact: true }).click()
    await expect(page.getByText("they're already an admin here")).toBeVisible()
    await shot(page, 'invite-already-a-member')
  })
})
