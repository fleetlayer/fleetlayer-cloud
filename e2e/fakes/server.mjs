// Stand-ins for the outside services the app calls, for the end-to-end tests: scripts/ci/e2e starts this before the
// app and points the app's development-only settings at it. Everything is kept in memory and gone when it stops.
//
//   node e2e/fakes/server.mjs      (E2E_FAKES_PORT, default 5161)
//
// - Postmark (`FLEETLAYER_POSTMARK_API_URL=http://127.0.0.1:<port>/postmark`): `POST /postmark/email` takes a
//   message as Postmark does, refusing a wrong server token (401) and a message without the fields Postmark needs
//   (422), and keeps it.
// - For the tests: `GET /_fake/emails` lists the messages kept, oldest first; `POST /_fake/postmark` with
//   `{"fail": true}` makes Postmark refuse every message (HTTP 500) until `{"fail": false}`; `GET /_fake/up`.
import { createServer } from 'node:http'

const port = Number(process.env.E2E_FAKES_PORT ?? 5161)
// The server token the app must send, as scripts/ci/e2e sets FLEETLAYER_POSTMARK_SERVER_TOKEN.
const postmarkToken = process.env.E2E_POSTMARK_TOKEN ?? 'e2e-postmark-token'

const emails = []
let postmarkFails = false

function json(res, status, body) {
  res.writeHead(status, { 'content-type': 'application/json' })
  res.end(JSON.stringify(body))
}

async function body(req) {
  const chunks = []
  for await (const chunk of req) chunks.push(chunk)
  const text = Buffer.concat(chunks).toString('utf8')
  return text ? JSON.parse(text) : {}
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
}

createServer((req, res) => {
  const route = routes[`${req.method} ${new URL(req.url, 'http://fake').pathname}`]
  if (!route) return json(res, 404, { error: `the fakes have no ${req.method} ${req.url}` })
  Promise.resolve(route(req, res)).catch((e) => json(res, 500, { error: String(e) }))
}).listen(port, '127.0.0.1', () => console.log(`fakes on http://127.0.0.1:${port}`))
