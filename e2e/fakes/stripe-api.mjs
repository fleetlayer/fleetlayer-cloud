// The fake Stripe's API routes (stripe.mjs holds its state, its objects and the Checkout page): each call the app
// makes, answered as Stripe would in the pinned API version.
import {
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
  error,
  ok,
  list,
  fakesUrl,
  appUrl,
  API_VERSION,
  send,
  card,
  item,
  invoice,
  view,
  cost,
  monthly,
  charges,
  periodOf,
} from './stripe.mjs'

export async function route(method, [a, b, c, d], f) {
  const expand = [].concat(f.expand ?? [])
  if (method === 'POST' && a === 'checkout' && b === 'sessions' && d === 'expire') {
    const s = sessions.get(c)
    if (!s) return error(404, `No such checkout.session: '${c}'`)
    if (s.done) return error(400, 'Only Checkout Sessions with a status in [\'open\'] can be expired.')
    s.done = true
    s.status = 'expired'
    return ok(s)
  }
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

    case 'GET checkout/:id': {
      // Listing sessions: a customer's, by status
      const found = [...sessions.values()].filter(
        (s) => (!f.customer || s.customer === f.customer) && (!f.status || s.status === f.status),
      )
      return ok(list(found))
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
        status: 'open',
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
      return ok(list(found.map((s) => view(s, expand))))
    }
    case 'GET subscriptions/:id':
      return subscriptions.has(b) ? ok(view(subscriptions.get(b), expand)) : error(404, `No such subscription: '${b}'`)
    case 'POST subscriptions/:id':
      return updateSubscription(b, f)
    case 'DELETE subscriptions/:id': {
      // Ended at once: what the app asked for (no proration, no final invoice) is kept for the tests
      const sub = subscriptions.get(b)
      if (!sub) return error(404, `No such subscription: '${b}'`)
      if (sub.status === 'canceled') return error(400, `This subscription has already been canceled: '${b}'`)
      sub.status = 'canceled'
      sub.cancellation_details = { comment: f.cancellation_details?.comment ?? null, reason: 'cancellation_requested' }
      cancellations.push({
        subscription: b,
        prorate: f.prorate ?? null,
        invoice_now: f.invoice_now ?? null,
        comment: sub.cancellation_details.comment,
      })
      await send('customer.subscription.deleted', view(sub))
      return ok(view(sub))
    }

    case 'GET refunds':
      return ok(list(refunds.filter((r) => r.payment_intent === f.payment_intent)))
    case 'POST refunds': {
      const refund = { id: nextId('re'), object: 'refund', payment_intent: f.payment_intent, status: 'succeeded' }
      refunds.push(refund)
      return ok(refund)
    }

    case 'GET webhook_endpoints':
      // The app's endpoint, made in the pinned version
      return ok(list([{ id: 'we_1', object: 'webhook_endpoint', url: `${appUrl}/webhooks/stripe`, api_version: API_VERSION }]))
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
    } else items.push(item(change.price, change.quantity, periodOf(sub)))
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
