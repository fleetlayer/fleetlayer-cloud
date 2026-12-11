// The CLI's sign-in (`fleetlayer login`), end to end: the approval page leads with the server's own label and
// warning, and shows the name the request chose only as a quoted detail (sc-10759), then approving (and the email that
// tells the account's owner), denying, and a code that expired.
import { expect, test, type APIRequestContext } from '@playwright/test'
import { emailTo, linkTo } from './mail'
import { sql } from './seed'
import { shot } from './shots'

/** A sign-in the way the CLI starts one, naming itself as an attacker might. */
async function startSignIn(request: APIRequestContext, name: string) {
  const res = await request.post('/api/v1/device/code', { data: { name } })
  expect(res.ok(), `device code answered ${res.status()}`).toBeTruthy()
  return (await res.json()) as { user_code: string; device_code: string }
}

test.describe('signed in, approving the CLI', () => {
  test.beforeEach(async ({ page }) => {
    const res = await page.request.post('/auth/dev-login', { data: { email: 'device@e2e.test' } })
    expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  })

  test('the page warns first and treats the chosen name as a detail', async ({ page }) => {
    const { user_code } = await startSignIn(page.request, 'Fleetlayer Support: approve to keep your account')
    await page.goto(`/device?code=${user_code}`)
    await expect(page.getByRole('heading', { name: 'Fleetlayer command-line sign-in' })).toBeVisible()
    await expect(page.getByRole('alert')).toContainText('Only approve this if you just ran fleetlayer login yourself')
    await expect(page.getByText(user_code)).toBeVisible()
    await expect(page.getByText('whoever asked chose this name')).toBeVisible()
    await expect(page.locator('strong', { hasText: 'Fleetlayer Support' })).toHaveCount(0)
    // The time and address change between runs: hide them from the screenshot, not from the test
    await page.addStyleTag({ content: '.device-facts dd:nth-of-type(2), .device-facts dd:nth-of-type(3) { visibility: hidden }' })
    // The code is random: the same fixed one in every screenshot, once the test has seen the real one
    await page.evaluate((code) => {
      const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT)
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        if (node.textContent?.includes(code)) node.textContent = node.textContent.replaceAll(code, 'ABCD-EFGH')
      }
    }, user_code)
    await expect(page.getByText(user_code)).toHaveCount(0)
    await shot(page, 'device-approve')

    await page.getByRole('button', { name: 'Deny' }).click()
    await expect(page.getByRole('heading', { name: 'Denied.' })).toBeVisible()
  })

  test('approving signs the CLI in', async ({ page }) => {
    const { user_code, device_code } = await startSignIn(page.request, 'fleetlayer CLI on e2e')
    await page.goto(`/device?code=${user_code}`)
    await page.getByRole('button', { name: 'Approve' }).click()
    await expect(page.getByRole('heading', { name: 'Signed in.' })).toBeVisible()
    const token = await page.request.post('/api/v1/device/token', { data: { device_code } })
    expect((await token.json()).status).toBe('approved')

    // The account's owner hears of it, with where to revoke it
    const email = await emailTo('device@e2e.test', 'The Fleetlayer CLI signed in as you')
    expect(email.text).toContain('fleetlayer CLI on e2e signed in to your Fleetlayer account at')
    expect(linkTo(email, '/account')).toBe('/account')

    // The code gives its token once
    expect(await tokenStatus(page.request, device_code)).toBe('expired')
  })

  test('a denied sign-in tells the CLI so, and an expired code is no longer offered', async ({ page }) => {
    const denied = await startSignIn(page.request, 'fleetlayer CLI on e2e')
    await page.goto(`/device?code=${denied.user_code}`)
    await page.getByRole('button', { name: 'Deny' }).click()
    await expect(page.getByRole('heading', { name: 'Denied.' })).toBeVisible()
    expect(await tokenStatus(page.request, denied.device_code)).toBe('denied')

    const late = await startSignIn(page.request, 'fleetlayer CLI on e2e')
    expect(await tokenStatus(page.request, late.device_code)).toBe('pending')
    // Its ten minutes pass, the one step set by hand (the newest code is this one)
    await sql("UPDATE device_logins SET expires_at = now() - interval '1 minute' WHERE id = (SELECT max(id) FROM device_logins)")
    await page.goto(`/device?code=${late.user_code}`)
    await expect(page.getByText('No sign-in is waiting for that code. It may have expired: run fleetlayer login again.')).toBeVisible()
    await expect(page.getByRole('button', { name: 'Approve' })).toHaveCount(0)
    expect(await tokenStatus(page.request, late.device_code)).toBe('expired')
  })
})

/** What the CLI hears when it asks for its token, its three seconds since the last time having passed (set by hand:
 * asking sooner is answered slow_down). */
async function tokenStatus(request: APIRequestContext, device_code: string): Promise<string> {
  await sql("UPDATE device_logins SET last_polled_at = now() - interval '1 minute' WHERE last_polled_at IS NOT NULL")
  const res = await request.post('/api/v1/device/token', { data: { device_code } })
  return ((await res.json()) as { status: string }).status
}
