// Rows no screen makes, written straight to the database the e2e server uses (scripts/ci/e2e's DATABASE_URL): an
// invitation or a sign-in link that has expired, an organization's billing state. Only for what a test can't reach
// through the app; everything else goes through the pages, as a customer would.
import type { Page } from '@playwright/test'
import pg from 'pg'

let client: pg.Client | undefined

async function db(): Promise<pg.Client> {
  if (client) return client
  const url = process.env.DATABASE_URL
  if (!url) throw new Error('DATABASE_URL is unset: run the tests through scripts/ci/e2e, which sets it')
  client = new pg.Client({ connectionString: url })
  await client.connect()
  return client
}

/** Run one statement with `$1`-style parameters; its rows. */
export async function sql<T extends pg.QueryResultRow = pg.QueryResultRow>(
  text: string,
  params: unknown[] = [],
): Promise<T[]> {
  return (await (await db()).query<T>(text, params)).rows
}

/** Every pending invitation to the address `email` expires now, as if a week had passed. */
export async function expireInvitations(email: string) {
  await sql("UPDATE invitations SET expires_at = now() - interval '1 minute' WHERE lower(email) = $1 AND accepted_at IS NULL", [email])
}

/** Every sign-in link sent to `email` expires now, as if a quarter of an hour had passed. */
export async function expireSignInLinks(email: string) {
  await sql("UPDATE email_logins SET expires_at = now() - interval '1 minute' WHERE lower(email) = $1", [email])
}

/** Organization `slug` has the Team plan and its payment has been failing for 13 days: one day before it lapses. */
export async function paymentFailing(slug: string) {
  await sql(
    "UPDATE organizations SET plan = 'team', stripe_subscription_id = 'sub_e2e_' || slug, subscription_status = 'past_due', " +
      "billing_problem = 'The subscription''s last payment failed. Update the card in Manage billing.', " +
      "payment_failing_since = now() - interval '13 days' WHERE slug = $1",
    [slug],
  )
}

/** A new account accepts the terms (scripts/ci/e2e sets a version) on the page it lands on. */
export async function acceptTerms(page: Page) {
  await page.getByRole('button', { name: 'Accept and continue' }).click()
}

/** The organization's trial ended yesterday, as if two weeks had passed. */
export async function endTrial(slug: string) {
  await sql("UPDATE organizations SET trial_ends_at = now() - interval '1 day' WHERE slug = $1", [slug])
}

/** The organization's Stripe customer and subscription, as the app recorded them. */
export async function stripeIds(slug: string): Promise<{ customer: string; subscription: string }> {
  const [row] = await sql<{ customer: string; subscription: string }>(
    'SELECT stripe_customer_id AS customer, stripe_subscription_id AS subscription FROM organizations WHERE slug = $1',
    [slug],
  )
  if (!row?.customer || !row.subscription) throw new Error(`${slug} has no Stripe subscription yet`)
  return row
}
