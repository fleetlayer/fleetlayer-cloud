// The account page (frontend/src/pages/AccountPage.tsx): a personal access token is shown once, works on the API as
// its owner, and stops working when it's deleted; turning off plan-change emails stops them, and only them.
import { type Page, expect, request, test } from '@playwright/test'
import { emailTo, emailsTo } from './mail'
import { signedIn } from './session'
import { shot } from './shots'

test.describe.configure({ mode: 'serial' })

const owner = 'tia@e2e.test'
const org = 'tia'

let page: Page

test.beforeAll(async ({ browser }) => {
  page = await signedIn(browser, owner)
})

/** `GET /api/v1/whoami` with a bearer token, from a client with no session. */
async function whoami(token: string) {
  const api = await request.newContext({ baseURL: test.info().project.use.baseURL })
  const res = await api.get('/api/v1/whoami', { headers: { authorization: `Bearer ${token}` } })
  const body = res.ok() ? await res.json() : null
  await api.dispose()
  return { status: res.status(), body }
}

test('a personal access token is shown once, acts as its owner, and stops when deleted', async () => {
  await page.goto('/account')
  await page.getByLabel('Token name').fill('Deploy script')
  await page.getByRole('button', { name: 'Create token' }).click()
  const once = page.getByRole('status').filter({ hasText: 'Copy this token now.' })
  await expect(once).toContainText('It won’t be shown again.')
  const token = (await once.locator('code').textContent())!.trim()
  expect(token).toMatch(/^flc_/)

  const row = page.getByRole('row').filter({ hasText: 'Deploy script' })
  await expect(row).toContainText(`${token.slice(0, 10)}…`)
  await shot(page, 'account-token-created', [once.locator('code'), row.locator('td').nth(1)])

  expect(await whoami(token)).toEqual({
    status: 200,
    body: {
      principal: expect.objectContaining({ kind: 'user', name: 'tia' }),
      client: { source: 'token', token_name: 'Deploy script' },
    },
  })

  await feedback(token)

  // Leaving the page drops the token from it: it's never shown again
  await page.reload()
  await expect(page.getByText(token)).toHaveCount(0)

  await row.getByRole('button', { name: 'Delete Deploy script' }).click()
  await row.getByRole('button', { name: 'Keep' }).click()
  await row.getByRole('button', { name: 'Delete Deploy script' }).click()
  await row.getByRole('button', { name: 'Delete token' }).click()
  await expect(page.getByText('No tokens yet.')).toBeVisible()
  expect((await whoami(token)).status).toBe(401)
})

/** An agent's feedback with the token (`POST /api/v1/support/feedback`): a bad report is refused with what to send, a
 * good one is kept once even when sent twice, the team gets one email they can reply to (sc-10884), and staff read it. */
async function feedback(token: string) {
  const api = await request.newContext({
    baseURL: test.info().project.use.baseURL,
    extraHTTPHeaders: { authorization: `Bearer ${token}`, 'user-agent': 'e2e-agent/1.0' },
  })
  const bad = await api.post('/api/v1/support/feedback', { data: { title: 'x', kind: 'bug', description: 'y' } })
  expect(bad.status()).toBe(400)
  expect((await bad.json()).description).toContain('title (3 to 200 characters)')

  const report = {
    title: 'The plane card never says Running',
    kind: 'bug',
    description: 'It stayed on Starting for an hour.',
    impact: 'worked_around',
    tool: 'fleetlayer plane status',
    idempotency_key: 'e2e-feedback-1',
  }
  const first = await (await api.post('/api/v1/support/feedback', { data: report })).json()
  expect(first).toMatchObject({ duplicate: false, follow_up: expect.stringContaining('Nobody replies') })
  const again = await (await api.post('/api/v1/support/feedback', { data: report })).json()
  expect(again).toMatchObject({ duplicate: true, feedback: { id: first.feedback.id } })
  await api.dispose()

  const subject = `Fleetlayer bug: ${report.title}`
  const email = await emailTo('support@fleetlayer.ai', subject)
  expect(email.replyTo).toBe(owner)
  expect(email.text).toContain(`From: tia <${owner}>`)
  expect(email.text).toContain('Sent through: api, e2e-agent/1.0')
  expect(email.text).toContain(report.description)
  expect(await emailsTo('support@fleetlayer.ai', subject)).toHaveLength(1)

  const staff = await page.context().browser()!.newContext()
  const staffPage = await staff.newPage()
  await staffPage.request.post('/auth/dev-login', { data: { email: 'staff@e2e.test' } })
  await staffPage.goto('/staff/feedback')
  const item = staffPage.locator('section.panel').filter({ hasText: report.title })
  await expect(item).toHaveCount(1)
  await expect(item).toContainText(`tia <${owner}> · api (e2e-agent/1.0)`)
  await expect(item).toContainText('worked_around')
  await expect(item).toContainText('fleetlayer plane status')
  await expect(item).not.toContainText('not emailed yet')
  await staff.close()
}

/** Subscribe the organization through the fake Stripe's Checkout. */
async function subscribe() {
  await page.goto(`/${org}/billing`)
  await page.getByRole('listitem').filter({ hasText: 'Solo' }).getByRole('button', { name: 'Choose' }).click()
  await page.getByRole('button', { name: 'Pay with card 4242' }).click()
  await expect(page).toHaveURL(new RegExp(`/${org}/billing\\?checkout=success$`))
}

async function switchTo(plan: string) {
  await page.getByRole('listitem').filter({ hasText: plan }).getByRole('button', { name: 'Switch' }).click()
  await page.getByRole('button', { name: `Switch to ${plan}` }).click()
  await expect(page.locator('.usage-panel').getByText(plan, { exact: true })).toBeVisible()
}

test('plan-change emails can be turned off, and on again', async () => {
  await page.goto('/account')
  const receipts = page.getByRole('checkbox', { name: 'Plan changes' })
  await expect(receipts).toBeChecked()
  // It follows the saved setting, so it changes once the server has it
  await receipts.click()
  await expect(receipts).not.toBeChecked()
  await page.reload()
  await expect(receipts).not.toBeChecked()

  await subscribe()
  await switchTo('Team')

  await page.goto('/account')
  await receipts.click()
  await expect(receipts).toBeChecked()
  await page.goto(`/${org}/billing`)
  await switchTo('Company')

  // The second change's email came, and the first, made while they were off, never did
  await emailTo(owner, `${org} is now on the Company plan`)
  expect(await emailsTo(owner, `${org} is now on the Team plan`)).toEqual([])
})
