// Stand-ins for the outside services the app calls, for the end-to-end tests: scripts/ci/e2e starts this before the
// app and points the app's development-only settings at it. Everything is kept in memory and gone when it stops.
//
//   node e2e/fakes/server.mjs      (E2E_FAKES_PORT, default 5161)
//
// - Postmark (`FLEETLAYER_POSTMARK_API_URL=http://127.0.0.1:<port>/postmark`): `POST /postmark/email` takes a
//   message as Postmark does, refusing a wrong server token (401) and a message without the fields Postmark needs
//   (422), and keeps it.
// - Stripe (`FLEETLAYER_STRIPE_API_URL=http://127.0.0.1:<port>/stripe/v1`, e2e/fakes/stripe.mjs): the API calls the app
//   makes, the Checkout page it sends people to (`/stripe/checkout/<id>`), the portal and invoice pages, and signed
//   webhooks to the app (`E2E_APP_URL`).
// - The cell provisioner (`FLEETLAYER_CELLS_URL=http://127.0.0.1:<port>/cells`, e2e/fakes/cells.mjs): its signed API,
//   answered from the contract's examples; `GET /_fake/cells` is its state, and `POST /_fake/cells` moves a cell on.
// - For the tests: `GET /_fake/emails` lists the messages kept, oldest first; `POST /_fake/postmark` with
//   `{"fail": true}` makes Postmark refuse every message (HTTP 500) until `{"fail": false}`; `GET /_fake/stripe` is
//   Stripe's state, and `POST /_fake/stripe` makes something happen there (e2e/tests/stripe.ts); `GET /_fake/up`.
import { createServer } from 'node:http'
import * as cells from './cells.mjs'
import * as stripe from './stripe.mjs'

const port = Number(process.env.E2E_FAKES_PORT ?? 5161)
// The server token the app must send, as scripts/ci/e2e sets FLEETLAYER_POSTMARK_SERVER_TOKEN.
const postmarkToken = process.env.E2E_POSTMARK_TOKEN ?? 'e2e-postmark-token'

const emails = []
let postmarkFails = false

function json(res, status, body) {
  res.writeHead(status, { 'content-type': 'application/json' })
  res.end(JSON.stringify(body))
}

async function raw(req) {
  const chunks = []
  for await (const chunk of req) chunks.push(chunk)
  return Buffer.concat(chunks)
}

async function text(req) {
  return (await raw(req)).toString('utf8')
}

async function body(req) {
  const t = await text(req)
  return t ? JSON.parse(t) : {}
}

function html(res, status, page) {
  res.writeHead(status, { 'content-type': 'text/html; charset=utf-8' })
  res.end(page)
}

/** `/stripe/...`: the API, and the pages Stripe would show the person. */
async function stripeRoute(req, res, url) {
  const path = url.pathname.slice('/stripe/'.length)
  if (path.startsWith('v1/')) {
    // A GET's and a DELETE's parameters come in the query (as Stripe's libraries send them), a POST's in its body
    const form = stripe.parseForm(req.method === 'POST' ? await text(req) : url.search.slice(1))
    const { status, body: answer } = await stripe.api(req.method, path.slice(3), form, req.headers)
    return json(res, status, answer)
  }
  const checkout = path.match(/^checkout\/([\w]+)$/)
  if (checkout && req.method === 'GET') {
    const page = stripe.checkoutPageFor(checkout[1])
    return html(res, page.status, page.html)
  }
  if (checkout && req.method === 'POST') {
    const outcome = new URLSearchParams(await text(req)).get('outcome')
    const done = await stripe.finishCheckout(checkout[1], outcome)
    if (done.redirect) {
      res.writeHead(303, { location: done.redirect })
      return res.end()
    }
    return html(res, done.status, done.html)
  }
  if (path === 'portal') {
    const back = url.searchParams.get('return_url') ?? '/'
    return html(res, 200, `<!doctype html><title>Fake Stripe portal</title><h1>Fake Stripe customer portal</h1>
<p><a href="${back.replace(/"/g, '&quot;')}">Return to Fleetlayer</a></p>`)
  }
  const invoice = path.match(/^invoices\/(\d+)$/)
  if (invoice) {
    const page = req.method === 'POST' ? await stripe.payInvoicePage(Number(invoice[1])) : stripe.invoicePage(Number(invoice[1]))
    return html(res, page.status, page.html)
  }
  if (path.startsWith('invoices/')) return html(res, 200, '<!doctype html><title>Invoice</title><h1>Fake invoice PDF</h1>')
  return json(res, 404, { error: `the fake Stripe has no ${req.method} ${url.pathname}` })
}

/** `POST /_fake/stripe`: `{action: "declining", customer, on}`, `{action: "renew", subscription, final?}` or
 * `{action: "end", subscription}`. */
async function stripeControl(req, res) {
  const b = await body(req)
  if (b.action === 'declining') stripe.setDeclining(b.customer, b.on !== false)
  else if (b.action === 'renew') await stripe.renew(b.subscription, { final: Boolean(b.final) })
  else if (b.action === 'end') await stripe.end(b.subscription)
  else return json(res, 400, { error: `no action ${b.action}` })
  return json(res, 200, { ok: true })
}

async function postmarkEmail(req, res) {
  if (req.headers['x-postmark-server-token'] !== postmarkToken) {
    return json(res, 401, { ErrorCode: 10, Message: 'Bad or missing Server API token.' })
  }
  const message = await body(req)
  if (postmarkFails) return json(res, 500, { ErrorCode: 0, Message: 'The fake Postmark was told to fail.' })
  for (const field of ['From', 'To', 'Subject', 'TextBody', 'HtmlBody']) {
    if (typeof message[field] !== 'string' || !message[field]) {
      return json(res, 422, { ErrorCode: 300, Message: `Invalid '${field}'.` })
    }
  }
  emails.push({
    from: message.From,
    to: message.To,
    replyTo: message.ReplyTo ?? null,
    subject: message.Subject,
    text: message.TextBody,
    html: message.HtmlBody,
  })
  return json(res, 200, { ErrorCode: 0, Message: 'OK', MessageID: `fake-${emails.length}`, To: message.To })
}

const routes = {
  'GET /_fake/up': (_req, res) => json(res, 200, { ok: true }),
  'GET /_fake/emails': (_req, res) => json(res, 200, emails),
  'POST /_fake/postmark': async (req, res) => {
    postmarkFails = Boolean((await body(req)).fail)
    json(res, 200, { fail: postmarkFails })
  },
  'POST /postmark/email': postmarkEmail,
  'GET /_fake/stripe': (_req, res) => json(res, 200, stripe.state()),
  'GET /_fake/cells': (_req, res) => json(res, 200, cells.state()),
  'POST /_fake/cells': async (req, res) => {
    cells.control(await body(req))
    json(res, 200, cells.state())
  },
  'POST /_fake/stripe': stripeControl,
}

createServer((req, res) => {
  const url = new URL(req.url, 'http://fake')
  if (url.pathname.startsWith('/cells/')) {
    const path = url.pathname.slice('/cells'.length)
    return void raw(req)
      .then((bytes) => {
        const { status, body: answer } = cells.api(req, path, bytes)
        json(res, status, answer)
      })
      .catch((e) => json(res, 500, { error: String(e) }))
  }
  if (url.pathname.startsWith('/stripe/')) {
    return void stripeRoute(req, res, url).catch((e) => json(res, 500, { error: String(e) }))
  }
  const route = routes[`${req.method} ${url.pathname}`]
  if (!route) return json(res, 404, { error: `the fakes have no ${req.method} ${req.url}` })
  Promise.resolve(route(req, res)).catch((e) => json(res, 500, { error: String(e) }))
}).listen(port, '127.0.0.1', () => console.log(`fakes on http://127.0.0.1:${port}`))
