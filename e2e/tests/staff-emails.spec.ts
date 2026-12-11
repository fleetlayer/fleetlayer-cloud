// A failed email, end to end (app/src/notify/outbox.rs, /staff/emails): Postmark refuses a sign-in link, it fails after
// its fifth try, staff see it with Postmark's error, and Retry sends it once Postmark works again. The hours between the
// first and the fifth try are the one step set by hand.
import { expect, test } from '@playwright/test'
import { runScheduled } from './cells'
import { emailTo, emailsTo } from './mail'
import { sql } from './seed'
import { signedIn } from './session'

const fakes = process.env.E2E_FAKES_URL ?? 'http://127.0.0.1:5161'
const postmarkFails = (fail: boolean) =>
  fetch(`${fakes}/_fake/postmark`, { method: 'POST', body: JSON.stringify({ fail }) })

/** The state of the newest email to `to`, as the outbox keeps it. */
async function outbox(to: string): Promise<{ state: string; attempts: number } | undefined> {
  const rows = await sql<{ state: string; attempts: number }>(
    'SELECT state, attempts FROM emails WHERE recipient = $1 ORDER BY id DESC LIMIT 1',
    [to],
  )
  return rows[0]
}

test.afterEach(() => postmarkFails(false))

test('an email Postmark refuses fails after five tries, and staff send it again', async ({ browser }) => {
  const uma = 'uma@e2e.test'
  await (await signedIn(browser, uma)).context().close()
  await postmarkFails(true)

  const login = await (await browser.newContext()).newPage()
  await login.goto('/login')
  await login.getByLabel('Email', { exact: true }).fill(uma)
  await login.getByRole('button', { name: 'Email me a sign-in link' }).click()
  await expect.poll(async () => (await outbox(uma))?.attempts, { message: 'the first try' }).toBe(1)
  expect((await outbox(uma))?.state).toBe('pending')

  // Four more tries over the next hours, all refused: the fifth marks it failed
  await sql(
    "UPDATE emails SET attempts = 4, claimed_at = NULL WHERE id = (SELECT max(id) FROM emails WHERE recipient = $1)",
    [uma],
  )
  await runScheduled()
  await expect.poll(async () => (await outbox(uma))?.state, { message: 'the fifth try' }).toBe('failed')
  expect(await emailsTo(uma, 'sign-in link')).toHaveLength(0)

  const staff = await signedIn(browser, 'staff@e2e.test')
  await staff.goto('/staff/emails')
  const failed = staff.locator('.failed-email').filter({ hasText: `sign_in_link to ${uma}` })
  await expect(failed).toContainText('5 attempts, failed')
  await expect(failed).toContainText('The fake Postmark was told to fail.')

  await postmarkFails(false)
  await failed.getByRole('button', { name: 'Retry' }).click()
  await expect(failed).toHaveCount(0)
  await emailTo(uma, 'Your Fleetlayer sign-in link')
  expect((await outbox(uma))?.state).toBe('sent')
})
