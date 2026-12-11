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

/** A Checkout session as the fake Stripe holds it. */
interface Checkout {
  id: string
  customer: string
  mode: string
  /** open, complete or expired */
  status: string
  metadata?: Record<string, string>
  discounts: { coupon: string }[]
}

interface State {
  customers: { id: string; email: string; metadata: Record<string, string> }[]
  checkouts: Checkout[]
  subscriptions: Subscription[]
  invoices: Invoice[]
  /** Subscriptions ended at once (DELETE), with what the app asked for. */
  cancellations: { subscription: string; prorate: string | null; invoice_now: string | null; comment: string | null }[]
  refunds: { payment_intent: string }[]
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

/** The Checkout sessions of a Stripe customer. */
export async function checkoutsFor(customer: string): Promise<Checkout[]> {
  return (await stripe()).checkouts.filter((c) => c.customer === customer)
}

/** The Checkout sessions the app made for the organization with the database ID `orgId`. */
export async function checkoutsOf(orgId: number): Promise<Checkout[]> {
  return (await stripe()).checkouts.filter((c) => c.metadata?.organization_id === String(orgId))
}

async function control(body: Record<string, unknown>) {
  const res = await fetch(`${fakes}/_fake/stripe`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (!res.ok) throw new Error(`the fake Stripe answered ${JSON.stringify(body)} with ${res.status}: ${await res.text()}`)
}

/** From now on the customer's cards are declined (`on`), or work again. */
export const declining = (customer: string, on = true) => control({ action: 'declining', customer, on })

/** The subscription's period ends and Stripe charges for the next: paid, past due when the card is declined, or with
 * `final` (Stripe's last retry failing) unpaid. Its webhooks have reached the app when this returns. */
export const renew = (subscription: string, final = false) => control({ action: 'renew', subscription, final })

/** The subscription ends (its period ran out with renewal cancelled). */
export const end = (subscription: string) => control({ action: 'end', subscription })
