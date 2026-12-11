// What a signed-in person can't reach, as the browser shows it (the API's refusals are app/tests'): staff pages to
// someone who isn't staff, another organization's pages, and an address that's no page at all. Then signing out, which
// leaves nothing signed in behind it. Vera is no one else's: no other spec uses her address.
import { type Page, expect, test } from '@playwright/test'
import { signedIn } from './session'
import { shot } from './shots'

test.describe.configure({ mode: 'serial' })

let vera: Page

test.beforeAll(async ({ browser }) => {
  vera = await signedIn(browser, 'vera@e2e.test')
})

test('staff pages are not found for someone who isn’t staff, and say nothing of what they hold', async () => {
  for (const path of ['/staff', '/staff/waitlist', '/staff/feedback', '/staff/emails']) {
    await vera.goto(path)
    await expect(vera.getByRole('heading', { name: 'Not found' }), path).toBeVisible()
    await expect(vera.getByRole('table'), path).toHaveCount(0)
  }
  // Nor does the menu offer them
  await vera.locator('summary[aria-label="Account"]').click()
  await expect(vera.getByRole('link', { name: /\(staff\)/ })).toHaveCount(0)
  expect((await vera.request.get('/api/ui/staff/feedback')).status()).toBe(404)
  expect((await vera.request.get('/staff/waitlist.csv')).status()).toBe(404)
})

test('another organization’s pages are not found, so they don’t say it exists', async () => {
  // `owner` is seeded by scripts/ci/e2e, and Vera isn't one of its members
  for (const path of ['/owner', '/owner/billing', '/owner/billing/invoices', '/owner/start']) {
    await vera.goto(path)
    await expect(vera.getByRole('heading', { name: 'Not found' }), path).toBeVisible()
    await expect(vera.getByText('It doesn’t exist, or your account isn’t a member of its organization.')).toBeVisible()
  }
  await shot(vera, 'org-not-found')
  // An organization that doesn't exist reads the same, word for word, and the API answers both alike
  const seen = await vera.locator('main').innerText()
  await vera.goto('/no-such-org-here')
  await expect(vera.getByRole('heading', { name: 'Not found' })).toBeVisible()
  expect((await vera.locator('main').innerText()).replace('no-such-org-here', 'owner')).toBe(seen)
  for (const slug of ['owner', 'no-such-org-here']) {
    const res = await vera.request.get(`/api/ui/orgs/${slug}`, { headers: { accept: 'application/json' } })
    expect(res.status(), slug).toBe(404)
  }
  // The way back leads to her own organization, the one she has
  await vera.getByRole('link', { name: 'Your organizations' }).click()
  await expect(vera).toHaveURL(/\/vera$/)
  await expect(vera.getByRole('heading', { name: 'Not found' })).toHaveCount(0)
})

test('an address that is no page says so, with the way back', async () => {
  await vera.goto('/no/such/page')
  await expect(vera.getByRole('heading', { name: 'Page not found', level: 1 })).toBeVisible()
  await expect(vera.getByText('There’s nothing at this address, or you don’t have access to it.')).toBeVisible()
  await shot(vera, 'page-not-found')
})

test('signing out from the menu leaves nothing signed in', async () => {
  await vera.goto('/account')
  await vera.locator('summary[aria-label="Account"]').click()
  await vera.getByRole('button', { name: 'Sign out' }).click()
  await expect(vera.getByText('Join the waitlist').first()).toBeVisible()
  expect((await (await vera.request.get('/auth/session')).json()).signed_in).toBe(false)
  // A page that needs an account asks for a sign-in again, and the API answers as to no one
  await vera.goto('/account')
  await expect(vera.getByRole('heading', { name: 'Account', level: 1 })).toHaveCount(0)
  // Asked for JSON as the app asks: a guest is refused, not sent to sign in
  expect((await vera.request.get('/api/ui/me', { headers: { accept: 'application/json' } })).status()).toBe(401)
})
