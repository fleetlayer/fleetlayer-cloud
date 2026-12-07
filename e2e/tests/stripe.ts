// What the fake Stripe (e2e/fakes/stripe.mjs) holds, for checking what the app asked Stripe for.
const fakes = process.env.E2E_FAKES_URL ?? 'http://127.0.0.1:5161'

interface Item {
  price: { lookup_key: string; unit_amount: number }
  quantity: number
}

/** A subscription as the fake Stripe holds it. */
export interface Subscription {
  id: string
  customer: string
  status: string
  cancel_at_period_end: boolean
  metadata: Record<string, string>
  items: { data: Item[] }
}

interface Invoice {
  number: string
  customer: string
  total: number
  status: string
}

interface State {
  customers: { id: string; email: string; metadata: Record<string, string> }[]
  subscriptions: Subscription[]
  invoices: Invoice[]
}

/** Everything the fake Stripe holds now. */
export async function stripe(): Promise<State> {
  const res = await fetch(`${fakes}/_fake/stripe`)
  if (!res.ok) throw new Error(`the fake Stripe answered ${res.status}: is scripts/ci/e2e running it?`)
  return (await res.json()) as State
}

/** The subscriptions of the organization with the database ID `orgId`, as their metadata names it. */
export async function subscriptionsOf(orgId: number): Promise<Subscription[]> {
  return (await stripe()).subscriptions.filter((s) => s.metadata.organization_id === String(orgId))
}
