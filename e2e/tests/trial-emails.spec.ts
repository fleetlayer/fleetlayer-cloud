// The trial's emails (app/src/billing/notices.rs), sent for real: an organization with no plan hears three days before
// its trial ends and once it's over, each once per trial end, at its billing contact, with a link to choose a plan. The
// hourly job runs at once through `billing:trial-notices`; the trial's end is moved by hand, the one step not driven
// through the app.
import { expect, test } from '@playwright/test'
import { runTrialNotices } from './cells'
import { emailTo, emailsTo, linkTo } from './mail'
import { sql } from './seed'

const owner = 'tess@e2e.test'
const org = 'tess'

test('an organization with no plan hears its trial ends in two days, then that it is over, once each', async ({ page }) => {
  const res = await page.request.post('/auth/dev-login', { data: { email: owner } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  const setTrialEnd = (interval: string) =>
    sql('UPDATE organizations SET trial_ends_at = now() + $2::interval WHERE slug = $1', [org, interval])

  await setTrialEnd('2 days')
  await runTrialNotices()
  const ending = await emailTo(owner, 'trial ends in 2 days')
  expect(ending.text).toContain('and it has no plan yet')
  expect(linkTo(ending, `/${org}/billing`)).toBe(`/${org}/billing`)

  // The next hour's run doesn't send it again
  await runTrialNotices()
  expect(await emailsTo(owner, 'trial ends in')).toHaveLength(1)

  // Two weeks on: the organization is as old as its trial, and the trial ended yesterday
  await sql("UPDATE organizations SET created_at = now() - interval '15 days' WHERE slug = $1", [org])
  await setTrialEnd('-1 day')
  await runTrialNotices()
  const over = await emailTo(owner, 'trial is over')
  expect(over.text).toContain('It needs a plan before it starts anything new.')
  await runTrialNotices()
  expect(await emailsTo(owner, 'trial is over')).toHaveLength(1)
})
