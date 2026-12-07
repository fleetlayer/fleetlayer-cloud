// A person deletes their own account (sc-10770): its address typed again. The billing owner of an organization with
// others in it is told to hand the billing on first.
import { expect, test, type Page } from '@playwright/test'
import { emailTo, linkTo } from './mail'
import { shot } from './shots'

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
