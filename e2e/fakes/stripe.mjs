// A stand-in for the parts of Stripe's API the app uses (app/src/billing), for the end-to-end tests: the catalog,
// customers, the beta's coupon, Checkout (a page with a working card, a declined card and Cancel), subscriptions,
// payment methods,
// invoices and the customer portal. Each change Stripe would announce goes to the app's webhook, signed with the same
// secret the app checks (FLEETLAYER_STRIPE_WEBHOOK_SECRET): the app's own signature check runs unchanged.
//
// IDs count up from 1 (cus_1, sub_1, ...) and nothing reads the clock but event times and periods, so a run is the same
// every time. Everything is in memory.
import { createHmac } from 'node:crypto'

const key = process.env.E2E_STRIPE_KEY ?? 'sk_test_e2e'
const webhookSecret = process.env.E2E_STRIPE_WEBHOOK_SECRET ?? 'whsec_e2e'
const appUrl = process.env.E2E_APP_URL ?? 'http://127.0.0.1:5160'
const DAY = 86_400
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
  const event = { id: nextId('evt'), object: 'event', type, created: lastEventAt, livemode: false, data: { object } }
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

function item(priceId, quantity) {
  const price = prices.get(priceId)
  return { id: nextId('si'), object: 'subscription_item', price, quantity: Number(quantity ?? 1) }
}

function invoice(customer, sub, amount, status = 'paid') {
  const inv = {
    id: nextId('in'),
    object: 'invoice',
    number: `E2E-${String(invoices.length + 1).padStart(4, '0')}`,
    customer,
    subscription: sub?.id ?? null,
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
  return inv
}

const describe = (sub) => sub.items.data.map((i) => `${i.quantity} × ${i.price.lookup_key}`).join(', ')
/** What the items cost a month, after the subscription's coupon on the products it applies to. */
const cost = (sub, items) =>
  items.reduce((sum, i) => {
    const c = sub.discount?.coupon
    const off = c && c.applies_to.products.includes(i.price.product) ? c.percent_off : 0
    return sum + Math.round((i.price.unit_amount * i.quantity * (100 - off)) / 100)
  }, 0)
const monthly = (sub) => cost(sub, sub.items.data)
const charges = (customer) => !declining.has(customer)

function view(sub) {
  return { ...sub, items: { object: 'list', data: sub.items.data } }
}

/** A subscription's discount for a coupon ID: the coupon, ending its months from now (nothing for no coupon). */
function discountFor(id) {
  const coupon = id && coupons.get(id)
  if (!coupon) return null
  return { object: 'discount', coupon, end: now() + (coupon.duration_in_months ?? 0) * 30 * DAY }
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
  if (s.mode === 'setup') {
    card(s.customer, '1881')
    return { redirect: s.success_url }
  }
  const pm = card(s.customer, '4242')

  const trialEnd = s.subscription_data?.trial_end ? Number(s.subscription_data.trial_end) : null
  const sub = {
    id: nextId('sub'),
    object: 'subscription',
    customer: s.customer,
    status: trialEnd ? 'trialing' : 'active',
    cancel_at_period_end: false,
    current_period_end: trialEnd ?? now() + 30 * DAY,
    default_payment_method: pm.id,
    metadata: s.subscription_data?.metadata ?? {},
    items: { data: s.line_items.map((l) => item(l.price, l.quantity)) },
    // A coupon's discount as Stripe reports it on the subscription: the coupon, and when it ends
    discount: discountFor(s.discounts[0]?.coupon),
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
  const idem = headers['idempotency-key']
  if (idem && idempotent.has(idem)) return idempotent.get(idem)
  const result = await route(method, path.split('/'), form)
  if (idem && result.status === 200) idempotent.set(idem, result)
  return result
}

async function route(method, [a, b, c], f) {
  if (method === 'POST' && a === 'billing_portal' && b === 'configurations' && c) {
    return portalConfigs.has(c) ? ok(portalConfigs.get(c)) : error(404, `No such configuration: '${c}'`)
  }
  const at = `${method} ${a}${b ? '/:id' : ''}${c ? `/${c}` : ''}`
  switch (at) {
    case 'GET products/:id':
      return products.has(b) ? ok(products.get(b)) : error(404, `No such product: '${b}'`, 'resource_missing')
    case 'POST products':
      products.set(f.id, { id: f.id, object: 'product', name: f.name })
      return ok(products.get(f.id))
    case 'POST products/:id':
      Object.assign(products.get(b), { name: f.name })
      return ok(products.get(b))

    case 'GET prices': {
      const keys = [].concat(f.lookup_keys ?? [])
      return ok(list([...prices.values()].filter((p) => p.active && keys.includes(p.lookup_key))))
    }
    case 'POST prices': {
      for (const p of prices.values()) if (p.lookup_key === f.lookup_key) p.lookup_key = null
      const price = {
        id: nextId('price'),
        object: 'price',
        active: true,
        product: f.product,
        currency: f.currency,
        unit_amount: Number(f.unit_amount),
        lookup_key: f.lookup_key,
        recurring: { interval: f.recurring?.interval ?? 'month' },
      }
      prices.set(price.id, price)
      return ok(price)
    }

    case 'GET coupons/:id':
      return coupons.has(b) ? ok(coupons.get(b)) : error(404, `No such coupon: '${b}'`, 'resource_missing')
    case 'POST coupons': {
      const coupon = {
        id: f.id,
        object: 'coupon',
        name: f.name,
        percent_off: Number(f.percent_off),
        duration: f.duration,
        duration_in_months: Number(f.duration_in_months),
        applies_to: { products: [].concat(f.applies_to?.products ?? []) },
      }
      coupons.set(coupon.id, coupon)
      return ok(coupon)
    }

    case 'GET billing_portal/:id':
      return b === 'configurations' ? ok(list([...portalConfigs.values()])) : error(404, 'No such route')
    case 'POST billing_portal/:id': {
      if (b === 'sessions') {
        const url = `${fakesUrl}/stripe/portal?return_url=${encodeURIComponent(f.return_url ?? '')}`
        return ok({ id: nextId('bps'), object: 'billing_portal.session', url })
      }
      const config = { id: nextId('bpc'), object: 'billing_portal.configuration', metadata: f.metadata ?? {} }
      portalConfigs.set(config.id, config)
      return ok(config)
    }
    case 'POST customers': {
      const customer = {
        id: nextId('cus'),
        object: 'customer',
        name: f.name,
        email: f.email,
        metadata: f.metadata ?? {},
        invoice_settings: { default_payment_method: null },
      }
      customers.set(customer.id, customer)
      return ok(customer)
    }
    case 'GET customers/:id':
      return customers.has(b) ? ok(customers.get(b)) : error(404, `No such customer: '${b}'`, 'resource_missing')
    case 'POST customers/:id': {
      const customer = customers.get(b)
      if (!customer) return error(404, `No such customer: '${b}'`, 'resource_missing')
      if (f.invoice_settings?.default_payment_method) {
        customer.invoice_settings.default_payment_method = f.invoice_settings.default_payment_method
      }
      return ok(customer)
    }
    case 'DELETE customers/:id':
      customers.delete(b)
      return ok({ id: b, deleted: true })
    case 'GET customers/:id/payment_methods':
      // Newest first, as Stripe lists them
      return ok(list([...paymentMethods.values()].filter((p) => p.customer === b).reverse()))

    case 'GET payment_methods/:id':
      return paymentMethods.has(b) ? ok(paymentMethods.get(b)) : error(404, `No such PaymentMethod: '${b}'`)
    case 'POST payment_methods/:id/detach': {
      const pm = paymentMethods.get(b)
      if (!pm) return error(404, `No such PaymentMethod: '${b}'`)
      paymentMethods.delete(b)
      return ok({ ...pm, customer: null })
    }

    case 'POST checkout/:id': {
      const session = {
        id: nextId('cs'),
        object: 'checkout.session',
        mode: f.mode,
        customer: f.customer,
        success_url: f.success_url,
        cancel_url: f.cancel_url,
        client_reference_id: f.client_reference_id,
        metadata: f.metadata,
        line_items: f.line_items ?? [],
        subscription_data: f.subscription_data,
        discounts: f.discounts ?? [],
      }
      session.url = `${fakesUrl}/stripe/checkout/${session.id}`
      sessions.set(session.id, session)
      return ok(session)
    }

    case 'GET invoiceitems':
      // Seat changes prorated onto the next invoice (create_prorations): the fake keeps none pending
      return ok(list([]))

    case 'GET invoices': {
      // Newest first, a page at a time after `starting_after`, as Stripe lists them
      const theirs = invoices.filter((i) => i.customer === f.customer).reverse()
      const from = f.starting_after ? theirs.findIndex((i) => i.id === f.starting_after) + 1 : 0
      const limit = Number(f.limit ?? 10)
      const page = theirs.slice(from, from + limit)
      return ok({ ...list(page), has_more: from + limit < theirs.length })
    }

    case 'GET subscriptions': {
      const found = [...subscriptions.values()].filter(
        (s) => (!f.customer || s.customer === f.customer) && (!f.status || f.status === 'all' || s.status === f.status),
      )
      return ok(list(found.map(view)))
    }
    case 'GET subscriptions/:id':
      return subscriptions.has(b) ? ok(view(subscriptions.get(b))) : error(404, `No such subscription: '${b}'`)
    case 'POST subscriptions/:id':
      return updateSubscription(b, f)
  }
  return error(404, `the fake Stripe has no ${method} /v1/${[a, b, c].filter(Boolean).join('/')}`)
}

async function updateSubscription(id, f) {
  const sub = subscriptions.get(id)
  if (!sub) return error(404, `No such subscription: '${id}'`)
  const before = monthly(sub)
  const items = structuredClone(sub.items.data)
  for (const change of f.items ?? []) {
    const existing = change.id && items.find((i) => i.id === change.id)
    if (existing && change.deleted === 'true') items.splice(items.indexOf(existing), 1)
    else if (existing) {
      if (change.price) existing.price = prices.get(change.price)
      if (change.quantity) existing.quantity = Number(change.quantity)
    } else items.push(item(change.price, change.quantity))
  }
  const after = cost(sub, items)
  const charged = f.proration_behavior === 'always_invoice' && after > before && sub.status !== 'trialing'
  if (charged && f.payment_behavior === 'error_if_incomplete' && !charges(sub.customer)) {
    return error(402, 'Your card was declined.', 'card_declined')
  }
  sub.items.data = items
  if (f.cancel_at_period_end !== undefined) sub.cancel_at_period_end = f.cancel_at_period_end === 'true'
  if (f.default_payment_method) sub.default_payment_method = f.default_payment_method
  await send('customer.subscription.updated', view(sub))
  if (charged) await send('invoice.paid', invoice(sub.customer, sub, after - before))
  return ok(view(sub))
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
  sub.current_period_end = Math.max(sub.current_period_end, now()) + 30 * DAY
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

export const state = () => ({
  customers: [...customers.values()],
  checkouts: [...sessions.values()],
  subscriptions: [...subscriptions.values()].map(view),
  invoices,
})
