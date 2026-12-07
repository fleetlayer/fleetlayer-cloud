// The terms (sc-10775): someone who accepted an earlier version is told they changed, with where to read what changed,
// and accepting lets them in. A new account's first acceptance is in email-sign-in.spec.ts.
import { expect, test } from '@playwright/test'
import { sql } from './seed'
import { shot } from './shots'

test('changed terms are accepted again at the next visit', async ({ page }) => {
  const email = 'returning@e2e.test'
  const res = await page.request.post('/auth/dev-login', { data: { email, terms: false } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  await sql(
    `INSERT INTO terms_acceptances (user_id, version, accepted_at)
     SELECT id, '2026-01-01', now() - interval '30 days' FROM users WHERE email = $1`,
    [email],
  )

  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Our terms have changed' })).toBeVisible()
  await expect(page.getByRole('link', { name: 'See what changed' })).toBeVisible()
  await shot(page, 'terms-changed')
  await page.getByRole('button', { name: 'Accept and continue' }).click()
  await expect(page.getByRole('heading', { name: 'returning', level: 1 })).toBeVisible()
  const me = await (await page.request.get('/api/ui/me')).json()
  expect(me.terms.accepted).toBe(true)
})
