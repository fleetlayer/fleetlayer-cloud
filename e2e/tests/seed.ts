// Rows no screen makes, written straight to the database the e2e server uses (scripts/ci/e2e's DATABASE_URL): an
// invitation or a sign-in link that has expired, an organization's billing state. Only for what a test can't reach
// through the app; everything else goes through the pages, as a customer would.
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
