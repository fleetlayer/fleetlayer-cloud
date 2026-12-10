// Joining in one step, as fleetlayer.ai's homepage form does (app/src/waitlist_join.rs): one post with the address,
// the confirmation email, the confirmed page's optional questions, and the short email a confirmed address gets when
// it's typed again, whose link opens the same questions with the answers kept.
import { expect, test } from '@playwright/test'
import { emailTo, linkTo } from './mail'
import { sql } from './seed'
import { shotEveryLook, shotOf } from './shots'

const address = 'onestep@e2e.test'

test.describe.configure({ mode: 'serial' })

test('an address joins in one post, confirms, and answers the questions after', async ({ page }) => {
  // Other tests join from the same network address: start this one's count afresh
  await sql('DELETE FROM waitlist_attempts')
  const joined = await page.request.post('/waitlist/join', { data: { email: address, audience: 'team', website: '' } })
  expect(joined.status()).toBe(202)
  expect((await joined.json()).message).toBe("Check your inbox: we've sent you a link to confirm your address.")
  const malformed = await page.request.post('/waitlist/join', { data: { email: 'not an address' } })
  expect(malformed.status()).toBe(422)
  expect((await malformed.json()).message).toBe("That address doesn't look right.")

  await page.goto(linkTo(await emailTo(address, 'Confirm your place on the Fleetlayer waitlist'), '/waitlist/confirm'))
  await page.getByRole('button', { name: 'Confirm' }).click()
  await expect(page.getByRole('heading', { name: "You're on the waitlist" })).toBeVisible()
  await expect(page.getByLabel(/How do you run your agents today/)).toBeVisible()
  // Who it's for, as the homepage sent it
  await expect(page.getByLabel("My team's agents")).toBeChecked()
  await shotEveryLook(page, 'waitlist-confirmed-questions')

  await page.getByLabel('My own agents').check()
  await page.getByLabel(/How do you run your agents today/).fill('Four Codex sessions on a build box')
  await page.getByLabel(/GitHub or X handle/).fill('@onestep')
  await page.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByRole('heading', { name: 'Thanks for telling us' })).toBeVisible()
  await shotEveryLook(page, 'waitlist-questions-saved')
})

test('a confirmed address typed again hears it is on the list, with a link to its answers', async ({ page }) => {
  // One email to an address in ten minutes: as if the confirmation went eleven minutes ago
  await sql("UPDATE waitlist SET confirmation_sent_at = now() - interval '11 minutes' WHERE email = $1", [address])
  const again = await page.request.post('/waitlist/join', { data: { email: address, audience: null } })
  expect(again.status()).toBe(202)
  const email = await emailTo(address, "You're already on the Fleetlayer waitlist")
  expect(email.text).toContain('To leave the waitlist and delete everything we keep about you')
  await page.goto(linkTo(email, '/waitlist/confirm'))
  await expect(page.getByLabel(/How do you run your agents today/)).toHaveValue(
    'Four Codex sessions on a build box',
  )
  await expect(page.getByLabel(/GitHub or X handle/)).toHaveValue('@onestep')
  await expect(page.getByLabel('My own agents')).toBeChecked()
})

test('a form post without script goes back to the page that sent it', async ({ page }) => {
  const sent = await page.request.post('/waitlist/join', {
    form: { email: 'noscript@e2e.test', audience: 'own', website: '' },
    maxRedirects: 0,
  })
  expect(sent.status()).toBe(303)
  expect(sent.headers()['location']).toMatch(/\/\?waitlist=sent#waitlist$/)
})

test('staff see the already-on-the-list email', async ({ page }) => {
  const res = await page.request.post('/auth/dev-login', { data: { email: 'staff@e2e.test' } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  await page.goto('/staff/emails')
  const preview = page
    .locator('section.email-preview')
    .filter({ has: page.getByText('Waitlist: already on it', { exact: true }) })
  await expect(preview.getByText("Subject: You're already on the Fleetlayer waitlist")).toBeVisible()
  await shotOf(preview, 'email-waitlist-already')
})
