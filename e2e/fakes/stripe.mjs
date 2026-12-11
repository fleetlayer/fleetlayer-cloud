// A stand-in for the parts of Stripe's API the app uses (app/src/billing), for the end-to-end tests: the catalog,
// customers, the beta's coupon, Checkout (a page with a working card, a declined card and Cancel), subscriptions,
// payment methods,
// invoices and the customer portal. Each change Stripe would announce goes to the app's webhook, signed with the same
// secret the app checks (FLEETLAYER_STRIPE_WEBHOOK_SECRET): the app's own signature check runs unchanged.
//
// It answers in the shapes of the API version the app pins (API_VERSION, as in app/src/billing/stripe.rs) and refuses a
// call that asks for another, as the app reads only that version's: billing periods on subscription items, discounts by
// ID (expandable, each coupon under `source.coupon`), an invoice's subscription under `parent` and its payments only
// when expanded. Events say the same version, as an endpoint made in it sends them.
//
// IDs count up from 1 (cus_1, sub_1, ...) and nothing reads the clock but event times and periods, so a run is the same
// every time. Everything is in memory.
import { createHmac } from 'node:crypto'
import { route } from './stripe-api.mjs'

const key = process.env.E2E_STRIPE_KEY ?? 'sk_test_e2e'
const webhookSecret = process.env.E2E_STRIPE_WEBHOOK_SECRET ?? 'whsec_e2e'
const appUrl = process.env.E2E_APP_URL ?? 'http://127.0.0.1:5160'
const DAY = 86_400
/** The Stripe API version the app pins (`API_VERSION` in app/src/billing/stripe.rs): the shapes answered here. */
export const API_VERSION = '2026-11-18.endive'
const fakesUrl = process.env.E2E_FAKES_URL ?? 'http://127.0.0.1:5161'

const counters = {}
const nextId = (prefix) => `${prefix}_${(counters[prefix] = (counters[prefix] ?? 0) + 1)}`

const products = new Map()
const prices = new Map()
const portalConfigs = new Map()
const coupons = new Map()
const customers = new Map()
const sessions = new Map()
const subscriptions = new Map()
const paymentMethods = new Map()
const invoices = []
/** Discounts by ID, as subscriptions name them. */
const discounts = new Map()
/** Subscriptions ended at once (`DELETE /v1/subscriptions/:id`), with what the app asked for. */
const cancellations = []
/** Refunds, by payment intent. */
const refunds = []
const idempotent = new Map()
/** Customers whose cards are declined from now on (the tests' "the card stopped working"). */
const declining = new Set()
let lastEventAt = 0

export function error(status, message, code) {
  return { status, body: { error: { message, type: status === 402 ? 'card_error' : 'invalid_request_error', code } } }
}
const ok = (body) => ({ status: 200, body })
const list = (data) => ({ object: 'list', data, has_more: false })
const now = () => Math.floor(Date.now() / 1000)

/** `a[b][0][c]=1` form fields as nested objects and arrays, as Stripe reads them. */
export function parseForm(text) {
  const out = {}
  for (const [rawKey, value] of new URLSearchParams(text)) {
    const parts = rawKey.replace(/\]/g, '').split('[')
    let node = out
    parts.forEach((part, i) => {
      const last = i === parts.length - 1
      const key = part === '' ? node.length : /^\d+$/.test(part) ? Number(part) : part
      if (last) {
        if (part === '' || !(key in node)) node[key] = value
        else node[key] = [].concat(node[key], value)
      } else {
        const nextIsIndex = parts[i + 1] === '' || /^\d+$/.test(parts[i + 1])
        node[key] ??= nextIsIndex ? [] : {}
        node = node[key]
      }
    })
  }
  return out
}

// ---- Webhooks

async function send(type, object) {
  // Strictly increasing, as the app applies a subscription event only when it's newer than the last one
  lastEventAt = Math.max(now(), lastEventAt + 1)
  const event = {
    id: nextId('evt'),
    object: 'event',
    api_version: API_VERSION,
    type,
    created: lastEventAt,
    livemode: false,
    data: { object },
  }
  const payload = JSON.stringify(event)
  const t = now()
  const v1 = createHmac('sha256', webhookSecret).update(`${t}.${payload}`).digest('hex')
  const res = await fetch(`${appUrl}/webhooks/stripe`, {
    method: 'POST',
    headers: { 'content-type': 'application/json', 'stripe-signature': `t=${t},v1=${v1}` },
    body: payload,
  })
  if (!res.ok) throw new Error(`the app answered ${type} with ${res.status}: ${await res.text()}`)
}

// ---- Objects

function card(customer, last4) {
  const pm = {
    id: nextId('pm'),
    object: 'payment_method',
    type: 'card',
    customer,
    card: { brand: 'visa', last4, exp_month: 12, exp_year: 2034 },
  }
  paymentMethods.set(pm.id, pm)
  const c = customers.get(customer)
  c.invoice_settings.default_payment_method ??= pm.id
  return pm
}

/** A subscription item, billed for the period given (each item carries its own billing period). */
function item(priceId, quantity, period) {
  const price = prices.get(priceId)
  return {
    id: nextId('si'),
    object: 'subscription_item',
    price,
    quantity: Number(quantity ?? 1),
    current_period_start: period.start,
    current_period_end: period.end,
  }
}

/** The subscription's billing period: its items share one here. */
const periodOf = (sub) => ({ start: sub.items.data[0].current_period_start, end: sub.items.data[0].current_period_end })

function invoice(customer, sub, amount, status = 'paid') {
  const inv = {
    id: nextId('in'),
    object: 'invoice',
    number: `E2E-${String(invoices.length + 1).padStart(4, '0')}`,
    customer,
    // What generated it: the subscription, under `parent`
    parent: sub ? { type: 'subscription_details', subscription_details: { subscription: sub.id, metadata: {} } } : null,
    status,
    total: amount,
    amount_paid: status === 'paid' ? amount : 0,
    currency: 'usd',
    created: now(),
    lines: { data: [{ description: sub ? describe(sub) : 'Fleetlayer' }] },
    hosted_invoice_url: `${fakesUrl}/stripe/invoices/${invoices.length + 1}`,
    invoice_pdf: `${fakesUrl}/stripe/invoices/${invoices.length + 1}.pdf`,
    metadata: {},
  }
  invoices.push(inv)
  // A paid invoice's payment, with its intent: returned only when `payments` is expanded
  paymentsOf.set(inv.id, status === 'paid' && amount > 0 ? [{ payment: { type: 'payment_intent', payment_intent: nextId('pi') } }] : [])
  if (sub) sub.latest_invoice = inv.id
  return inv
}

/** Each invoice's payments (`invoice.payments`, includable). */
const paymentsOf = new Map()

/** An invoice as Stripe answers it, with its payments when asked for. */
function invoiceView(inv, expand = []) {
  return expand.includes('payments') ? { ...inv, payments: list(paymentsOf.get(inv.id) ?? []) } : inv
}

/** Pay an open invoice now (a person paying it on Stripe's invoice page): refused when the card declines. */
async function payInvoice(inv) {
  if (!charges(inv.customer)) return false
  inv.status = 'paid'
  inv.amount_paid = inv.total
  paymentsOf.set(inv.id, [{ payment: { type: 'payment_intent', payment_intent: nextId('pi') } }])
  const subId = inv.parent?.subscription_details?.subscription
  const sub = subId && subscriptions.get(subId)
  await send('invoice.paid', inv)
  if (sub && sub.status !== 'active' && sub.status !== 'canceled') {
    sub.status = 'active'
    await send('customer.subscription.updated', view(sub))
  }
  return true
}

const describe = (sub) => sub.items.data.map((i) => `${i.quantity} × ${i.price.lookup_key}`).join(', ')
/** What the items cost a month, after the subscription's coupon on the products it applies to. */
const cost = (sub, items) =>
  items.reduce((sum, i) => {
    const c = coupons.get(discounts.get(sub.discounts[0])?.source.coupon)
    const off = c && c.applies_to.products.includes(i.price.product) ? c.percent_off : 0
    return sum + Math.round((i.price.unit_amount * i.quantity * (100 - off)) / 100)
  }, 0)
const monthly = (sub) => cost(sub, sub.items.data)
const charges = (customer) => !declining.has(customer)

/** A subscription as Stripe answers it: discounts by ID unless expanded (`discounts`, `discounts.source.coupon`), and
 * its latest invoice by ID unless expanded (`latest_invoice`, `latest_invoice.payments`). */
function view(sub, expand = []) {
  const out = { ...sub, items: { object: 'list', data: sub.items.data } }
  if (expand.some((e) => e.startsWith('discounts'))) {
    out.discounts = sub.discounts.map((id) => {
      const d = structuredClone(discounts.get(id))
      if (expand.includes('discounts.source.coupon')) d.source.coupon = coupons.get(d.source.coupon)
      return d
    })
  }
  if (expand.some((e) => e.startsWith('latest_invoice')) && sub.latest_invoice) {
    const inv = invoices.find((i) => i.id === sub.latest_invoice)
    out.latest_invoice = invoiceView(inv, expand.includes('latest_invoice.payments') ? ['payments'] : [])
  }
  return out
}

/** A subscription's discount for a coupon ID, ending its months from now: its ID (nothing for no coupon). */
function discountFor(id, customer, subscription) {
  const coupon = id && coupons.get(id)
  if (!coupon) return []
  const d = {
    id: nextId('di'),
    object: 'discount',
    source: { type: 'coupon', coupon: coupon.id },
    customer,
    subscription,
    start: now(),
    end: now() + (coupon.duration_in_months ?? 0) * 30 * DAY,
  }
  discounts.set(d.id, d)
  return [d.id]
}

// ---- The checkout page

function checkoutPage(session, message = '') {
  const what =
    session.mode === 'setup'
      ? 'Add a card'
      : `Subscribe: ${session.line_items.map((l) => prices.get(l.price)?.lookup_key).join(', ')}`
  const button = (outcome, label) =>
    `<button name="outcome" value="${outcome}" type="submit">${label}</button>`
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Fake Stripe Checkout</title>
<style>body{font:16px/1.5 system-ui,sans-serif;max-width:480px;margin:48px auto;padding:0 24px;color:#1a1f36}
h1{font-size:22px}.error{color:#c0123c}button{display:block;width:100%;margin:12px 0;padding:10px;font:inherit}</style>
</head><body><h1>Fake Stripe Checkout</h1><p>${what}</p>${message ? `<p class="error" role="alert">${message}</p>` : ''}
<form method="post" action="/stripe/checkout/${session.id}">
${button('pay', session.mode === 'setup' ? 'Save card 1881' : 'Pay with card 4242')}
${button('decline', 'Pay with a declined card')}
${button('cancel', 'Cancel')}</form></body></html>`
}

/** `POST /stripe/checkout/:id`: what the person did on the Checkout page. A redirect, or the page again. */
export async function finishCheckout(id, outcome) {
  const s = sessions.get(id)
  if (!s || s.done) return { status: 404, html: '<p>That Checkout session has finished.</p>' }
  if (outcome === 'cancel') return { redirect: s.cancel_url }
  if (outcome === 'decline') return { status: 200, html: checkoutPage(s, 'Your card was declined.') }
  s.done = true
  s.status = 'complete'
  if (s.mode === 'setup') {
    card(s.customer, '1881')
    return { redirect: s.success_url }
  }
  const pm = card(s.customer, '4242')

  const trialEnd = s.subscription_data?.trial_end ? Number(s.subscription_data.trial_end) : null
  const period = { start: now(), end: trialEnd ?? now() + 30 * DAY }
  const subId = nextId('sub')
  const sub = {
    id: subId,
    object: 'subscription',
    customer: s.customer,
    status: trialEnd ? 'trialing' : 'active',
    cancel_at_period_end: false,
    default_payment_method: pm.id,
    metadata: s.subscription_data?.metadata ?? {},
    items: { data: s.line_items.map((l) => item(l.price, l.quantity, period)) },
    // The coupon's discount, by ID
    discounts: discountFor(s.discounts[0]?.coupon, s.customer, subId),
    latest_invoice: null,
  }
  subscriptions.set(sub.id, sub)
  const inv = invoice(s.customer, sub, trialEnd ? 0 : monthly(sub))
  await send('checkout.session.completed', {
    id: s.id,
    object: 'checkout.session',
    mode: 'subscription',
    customer: s.customer,
    subscription: sub.id,
    client_reference_id: s.client_reference_id,
    metadata: s.metadata ?? {},
  })
  await send('customer.subscription.created', view(sub))
  await send('invoice.paid', inv)
  return { redirect: s.success_url }
}

export function checkoutPageFor(id) {
  const s = sessions.get(id)
  return s ? { status: 200, html: checkoutPage(s) } : { status: 404, html: '<p>No such Checkout session.</p>' }
}

// ---- The API

/** One Stripe API call. `path` is after /v1/, `form` the parsed form or query. */
export async function api(method, path, form, headers) {
  if (headers.authorization !== `Basic ${Buffer.from(`${key}:`).toString('base64')}`) {
    return error(401, 'Invalid API Key provided.')
  }
  if (headers['stripe-version'] !== API_VERSION) {
    return error(400, `the fake Stripe answers only in API version ${API_VERSION}, not ${headers['stripe-version']}`)
  }
  const idem = headers['idempotency-key']
  if (idem && idempotent.has(idem)) return idempotent.get(idem)
  const result = await route(method, path.split('/'), form)
  if (idem && result.status === 200) idempotent.set(idem, result)
  return result
}

// ---- What the tests make happen (POST /_fake/stripe/...)

/** `{customer, declining}`: that customer's cards decline (or work again) from now on. */
export function setDeclining(customer, on) {
  if (on) declining.add(customer)
  else declining.delete(customer)
}

/** A renewal: the period ends and Stripe charges the card. Declined, the subscription goes past due (or, with
 * `final`, Stripe gives up: unpaid); paid, it's active again. */
export async function renew(subId, { final = false } = {}) {
  const sub = subscriptions.get(subId)
  if (!sub) throw new Error(`no subscription ${subId}`)
  const paid = charges(sub.customer)
  const inv = invoice(sub.customer, sub, monthly(sub), paid ? 'paid' : 'open')
  const end = Math.max(periodOf(sub).end, now())
  for (const i of sub.items.data) Object.assign(i, { current_period_start: end, current_period_end: end + 30 * DAY })
  if (paid) {
    sub.status = 'active'
    await send('invoice.paid', inv)
  } else {
    sub.status = final ? 'unpaid' : 'past_due'
    await send('invoice.payment_failed', inv)
  }
  await send('customer.subscription.updated', view(sub))
}

/** The period ended with renewal cancelled (or staff ended it): the subscription is deleted. */
export async function end(subId) {
  const sub = subscriptions.get(subId)
  if (!sub) throw new Error(`no subscription ${subId}`)
  sub.status = 'canceled'
  await send('customer.subscription.deleted', view(sub))
}

/** The customer's open invoice paid now, as on Stripe's invoice page: false when there's none or the card declines. */
export async function payOpenInvoice(customer) {
  const inv = invoices.find((i) => i.customer === customer && i.status === 'open')
  return inv ? payInvoice(inv) : false
}

/** A hosted invoice page's invoice (`/stripe/invoices/<n>`). */
export const invoiceAt = (n) => invoices[n - 1]

/** Stripe's hosted invoice page (`GET /stripe/invoices/<n>`): its number, amount and state, and a Pay button while
 * it's open. */
export function invoicePage(n, message = '') {
  const inv = invoiceAt(n)
  if (!inv) return { status: 404, html: '<p>No such invoice.</p>' }
  const amount = `$${(inv.total / 100).toFixed(2)}`
  const pay =
    inv.status === 'open'
      ? `<form method="post" action="/stripe/invoices/${n}"><button type="submit">Pay ${amount} with card 4242</button></form>`
      : `<p>Invoice ${inv.status}.</p>`
  return {
    status: 200,
    html: `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Fake Stripe invoice</title></head>
<body><h1>Invoice ${inv.number}</h1><p>${amount}</p>${message ? `<p role="alert">${message}</p>` : ''}${pay}</body></html>`,
  }
}

/** `POST /stripe/invoices/<n>`: the person pays it on that page; the page again, saying how it went. */
export async function payInvoicePage(n) {
  const inv = invoiceAt(n)
  if (!inv || inv.status !== 'open') return invoicePage(n)
  return invoicePage(n, (await payInvoice(inv)) ? '' : 'Your card was declined.')
}

export { payInvoice }

export const state = () => ({
  customers: [...customers.values()],
  checkouts: [...sessions.values()],
  subscriptions: [...subscriptions.values()].map((s) => view(s, ['discounts.source.coupon'])),
  invoices,
  cancellations,
  refunds,
})

// What the API routes (stripe-api.mjs) share with the rest
export {
  products,
  prices,
  portalConfigs,
  coupons,
  customers,
  sessions,
  subscriptions,
  paymentMethods,
  invoices,
  discounts,
  cancellations,
  refunds,
  nextId,
  ok,
  list,
  fakesUrl,
  appUrl,
  send,
  card,
  item,
  invoice,
  view,
  cost,
  monthly,
  charges,
  periodOf,
}
