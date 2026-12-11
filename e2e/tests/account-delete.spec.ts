// A person deletes their own account (sc-10770): its address typed again. The billing owner of an organization with
// others in it is told to hand the billing on first.
import { expect, test, type Page } from '@playwright/test'
import { emailTo, linkTo } from './mail'
import { endTrial, stripeIds } from './seed'
import { shot } from './shots'
import { checkoutsFor, end } from './stripe'

async function signIn(page: Page, email: string) {
  const res = await page.request.post('/auth/dev-login', { data: { email } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
}

test('the billing owner of a team is told what to do before deleting their account', async ({ page }) => {
  await signIn(page, 'owner@e2e.test')
  await page.goto('/account')
  await expect(page.getByRole('heading', { name: 'Delete your account' })).toBeVisible()
  await expect(page.getByText(/you.re the billing owner of .*hand the billing on/)).toBeVisible()
  await expect(page.getByRole('button', { name: 'Delete account' })).toHaveCount(0)
  await shot(page, 'account-delete-blocked')
})

test('a person deletes their account and is signed out', async ({ page }) => {
  await signIn(page, 'leaver@e2e.test')
  await page.goto('/account')
  const button = page.getByRole('button', { name: 'Delete account' })
  await expect(button).toBeDisabled()
  await page.getByLabel('Type leaver@e2e.test to confirm').fill('leaver@e2e.test')
  await expect(button).toBeEnabled()
  await shot(page, 'account-delete')
  await button.click()
  await expect(page.getByRole('heading', { name: 'Join the waitlist' })).toBeVisible()
  const me = await page.request.get('/api/ui/me', { headers: { accept: 'application/json' } })
  expect(me.status()).toBe(401)
})

test('a delete asks for a fresh sign-in when the last one is old', async ({ page }) => {
  const res = await page.request.post('/auth/dev-login', { data: { email: 'stale@e2e.test', recent: false } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  await page.goto('/account')
  await page.getByLabel('Type stale@e2e.test to confirm').fill('stale@e2e.test')
  await page.getByRole('button', { name: 'Delete account' }).click()
  await expect(page.getByRole('alert')).toContainText('sign in again to delete')
  await expect(page.getByRole('alert').getByRole('button', { name: /email me a link/i })).toBeVisible()
  await shot(page, 'delete-sign-in-again')
  expect((await page.request.get('/api/ui/me', { headers: { accept: 'application/json' } })).status()).toBe(200)

  // Signing in again from the prompt, while still signed in, runs a real sign-in and comes back to the delete
  await page.getByRole('alert').getByLabel('Or sign in with a link by email').fill('stale@e2e.test')
  await page.getByRole('alert').getByRole('button', { name: /email me a link/i }).click()
  await expect(page.getByRole('heading', { name: 'Check your inbox' })).toBeVisible()
  await page.goto(linkTo(await emailTo('stale@e2e.test', 'Your Fleetlayer sign-in link'), '/auth/email/sign-in'))
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page).toHaveURL(/\/account$/)
  await page.getByLabel('Type stale@e2e.test to confirm').fill('stale@e2e.test')
  await page.getByRole('button', { name: 'Delete account' }).click()
  await expect(page.getByRole('heading', { name: 'Join the waitlist' })).toBeVisible()
})

test('a subscribed person is told to let the subscription end first; then the delete expires their open Checkout', async ({
  page,
}) => {
  const email = 'rowan@e2e.test'
  await signIn(page, email)
  await endTrial('rowan')
  await page.goto('/rowan/billing')
  const subscribe = page.locator('.plans').getByRole('button', { name: 'Subscribe' })
  await subscribe.click()
  await page.getByRole('button', { name: 'Cancel' }).click()
  await subscribe.click()
  await page.getByRole('button', { name: 'Pay with card 4242' }).click()
  await expect(page.locator('.usage-panel').getByText('Fleetlayer Cloud', { exact: true })).toBeVisible()
  const ids = await stripeIds('rowan')

  // Their own organization can't be deleted on its own page, so the way out is to let the subscription end
  await page.goto('/account')
  await expect(page.getByRole('listitem').filter({ hasText: 'would be deleted with it' })).toHaveText(
    /would be deleted with it, but its subscription is still running\. Stop its renewal on its billing page, then delete your account once the subscription has ended$/,
  )
  await expect(page.getByRole('button', { name: 'Delete account' })).toHaveCount(0)
  await shot(page, 'account-delete-subscribed')

  await end(ids.subscription)
  await page.goto('/account')
  await page.getByLabel(`Type ${email} to confirm`).fill(email)
  await page.getByRole('button', { name: 'Delete account' }).click()
  await expect(page.getByRole('heading', { name: 'Join the waitlist' })).toBeVisible()
  expect((await checkoutsFor(ids.customer)).map((c) => c.status).sort()).toEqual(['complete', 'expired'])
  const told = await emailTo(email, 'Your Fleetlayer account was deleted')
  expect(told.text).toContain('organizations only you belonged to were deleted with it')
})
