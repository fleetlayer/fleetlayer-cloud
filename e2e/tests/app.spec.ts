// The waitlist, sign-in and the staff pages, end to end. The server runs with APP_ENV=local and the development
// sign-in on (scripts/ci/e2e), and `staff@e2e.test` is made staff before the tests start.
import { expect, test } from '@playwright/test'
import { shot } from './shots'

const visitor = 'visitor@e2e.test'

test('someone joins the waitlist', async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Join the waitlist' })).toBeVisible()
  await shot(page, 'waitlist')

  await page.getByLabel(/email/i).fill(visitor)
  await page.getByRole('button', { name: 'Join the waitlist' }).click()
  await expect(page.getByRole('heading', { name: 'Check your inbox' })).toBeVisible()
  await shot(page, 'waitlist-sent')
})

test('the sign-in page offers GitHub', async ({ page }) => {
  await page.goto('/login')
  await expect(page.locator('a[href*="/auth/github"]').first()).toBeVisible()
  await shot(page, 'login')
})

test.describe('signed in as staff', () => {
  test.beforeEach(async ({ page }) => {
    const res = await page.request.post('/auth/dev-login', { data: { email: 'staff@e2e.test' } })
    expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  })

  test('the waitlist page lists the new address, and its CSV has it', async ({ page }) => {
    await page.goto('/staff/waitlist')
    await expect(page.getByRole('heading', { name: 'Waitlist' })).toBeVisible()
    await expect(page.getByText(visitor)).toBeVisible()
    // The weeks are dated from today
    await shot(page, 'staff-waitlist', [page.locator('.waitlist-weeks td.week')])

    const csv = await page.request.get('/staff/waitlist.csv')
    expect(csv.status()).toBe(200)
    expect(csv.headers()['content-disposition']).toContain('attachment')
    expect(await csv.text()).toContain(visitor)
  })

  test('the staff and account pages open', async ({ page }) => {
    await page.goto('/staff')
    await expect(page.getByRole('heading', { name: 'Sign-ups' })).toBeVisible()
    await shot(page, 'staff')

    await page.goto('/account')
    await expect(page.getByRole('heading', { name: 'Account', exact: true })).toBeVisible()
    await shot(page, 'account')
  })
})
