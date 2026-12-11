// The plan's seats follow the members (app/src/billing/seats.rs) on an organization subscribed through the fake
// Stripe: someone joining raises the subscription's quantity, and their removal lowers it again, each once the
// minute's scheduled jobs run. The seats job notices any change to the members, whatever made it, so the person joins
// by a row written straight to the database here (the invitation's own path is in orgs-invitations.spec.ts); the
// removal is the members table's.
import { type Page, expect, test } from '@playwright/test'
import { runScheduled } from './cells'
import { endTrial, sql } from './seed'
import { subscriptionsOf } from './stripe'

const owner = 'sima@e2e.test'
const joiner = 'sami@e2e.test'
const org = { slug: 'seat-co', name: 'Seat Co' }

let page: Page

/** The quantity Stripe bills for, after the scheduled jobs have run. */
async function seats(orgId: number) {
  await runScheduled()
  const [sub] = await subscriptionsOf(orgId)
  return sub?.items.data[0]?.quantity
}

test('seats follow the members of a subscribed organization', async ({ browser }) => {
  page = await (await browser.newContext()).newPage()
  for (const email of [joiner, owner]) {
    const res = await page.request.post('/auth/dev-login', { data: { email } })
    expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
  }
  const made = await page.request.post('/api/ui/orgs', { data: org, headers: { 'sec-fetch-site': 'same-origin' } })
  expect(made.ok(), `creating answered ${made.status()}`).toBeTruthy()
  await endTrial(org.slug)
  const [{ id }] = await sql<{ id: number }>('SELECT id FROM organizations WHERE slug = $1', [org.slug])

  await page.goto(`/${org.slug}/billing`)
  await page.locator('.plans').getByRole('button', { name: 'Subscribe' }).click()
  await page.getByRole('button', { name: 'Pay with card 4242' }).click()
  await expect(page.locator('.usage-panel').getByText('Fleetlayer Cloud', { exact: true })).toBeVisible()
  await expect.poll(() => seats(id)).toBe(1)

  await sql(
    `INSERT INTO memberships (organization_id, user_id, role, source, created_at, updated_at)
     SELECT $1, u.id, 'member', 'invite', now(), now() FROM users u WHERE u.email = $2`,
    [id, joiner],
  )
  await expect.poll(() => seats(id)).toBe(2)

  await page.goto(`/${org.slug}`)
  const row = page.getByRole('row').filter({ hasText: joiner })
  await row.getByRole('button', { name: 'Remove' }).click()
  await row.getByRole('button', { name: 'Remove' }).click()
  await expect(row).toHaveCount(0)
  await expect.poll(() => seats(id)).toBe(1)
  const [after] = await sql<{ seats: number }>('SELECT seats FROM organizations WHERE id = $1', [id])
  expect(after?.seats).toBe(1)
})
