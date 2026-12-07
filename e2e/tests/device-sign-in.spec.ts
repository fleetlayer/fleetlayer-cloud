// The CLI's sign-in (`fleetlayer login`), end to end: the approval page leads with the server's own label and
// warning, and shows the name the request chose only as a quoted detail (sc-10759), then approving and denying.
import { expect, test, type APIRequestContext } from '@playwright/test'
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
  })
})
