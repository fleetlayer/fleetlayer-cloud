// A stand-in for the cell provisioner (fleetlayer-cells provision) that starts hosted planes, for the end-to-end tests.
// It answers only from the contract's examples (app/tests/provisioner-contract/*.json, copied from the provisioner's
// repository by scripts/refresh-provisioner-contract), each about cell `acme`: the answer for another cell is the same
// example with `acme` replaced by its name. The one call the contract has no example for yet, the setup code, is
// answered in the shape app/src/cells.rs documents, and says so.
//
// Every request must carry the app's signature (`Fleetlayer-Signature`), checked as the provisioner checks it: the
// public key of FLEETLAYER_CELLS_SIGNING_KEY's seed, the host, a time within 300 seconds and a nonce not seen before.
// An unsigned or wrongly signed request gets the contract's 401 and is counted in `refused`.
//
// A new cell stays `creating` until a test moves it on (`POST /_fake/cells`), as a cell waits on the cluster.
//
// Support windows (sc-10773) come from the contract's support-window examples too. Each new one gets an ID of its own
// and today's times (so a page shows "just now", never the examples' fixed dates). It waits until a test has an owner
// approve it (`{name, open: true}`). The fake doesn't check the staff signatures; the plane does.
import { createHash, createPrivateKey, createPublicKey, randomInt, verify } from 'node:crypto'
import { readFileSync, readdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const dir = join(dirname(fileURLToPath(import.meta.url)), '../../app/tests/provisioner-contract')
const examples = Object.fromEntries(
  readdirSync(dir)
    .filter((f) => f.endsWith('.json'))
    .map((f) => [f.slice(0, -'.json'.length), JSON.parse(readFileSync(join(dir, f), 'utf8'))]),
)

/** The provisioner's reasons, from the contract's refusal of another. */
const REASONS = ['unpaid', 'owner', 'support', 'deleted']
const NAME = /^[a-z0-9](?:[a-z0-9-]{0,56}[a-z0-9])?$/

/** Each cell by name: `{plane, state, reasons}`, `state` being one of `creating`, `waiting` (running, waiting for its
 * owner), `ready` (set up), `failed` or `suspended`. A cell removed (`gone`) is forgotten. */
const cells = new Map()
const requests = []
let refused = 0
let burst = false
const seen = new Set()

/** Example `name`'s answer about cell `cell`: `acme` replaced by its name throughout. */
function answer(name, cell, change = {}) {
  const ex = examples[name]
  const body = JSON.parse(JSON.stringify(ex.body).replaceAll('acme', cell))
  return { status: ex.status, body: { ...body, ...change } }
}

/** The contract's answer for a cell as it stands. */
function current(name) {
  const c = cells.get(name)
  const reasons = { suspended_reasons: c.reasons }
  if (c.state === 'creating') return { ...answer('create', name), status: 200 }
  if (c.state === 'waiting') return answer('get-waiting-for-owner', name)
  if (c.state === 'failed') return answer('get-failed', name)
  if (c.state === 'suspended') return answer('get-suspended', name, reasons)
  return answer('get-ready', name)
}

function publicKey() {
  const seed = Buffer.from(process.env.E2E_CELLS_SIGNING_KEY ?? '', 'base64')
  if (seed.length !== 32) return null
  const der = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), seed])
  return createPublicKey(createPrivateKey({ key: der, format: 'der', type: 'pkcs8' }))
}
const key = publicKey()

/** Whether the request is signed by the app's key, as app/src/cells.rs signs it. */
function signed(req, path, raw) {
  const header = req.headers['fleetlayer-signature']
  if (!key || typeof header !== 'string') return false
  const parts = Object.fromEntries(header.split(',').map((p) => [p.slice(0, p.indexOf('=')), p.slice(p.indexOf('=') + 1)]))
  const t = Number(parts.t)
  if (!parts.keyid || !parts.n || !parts.sig || !(Math.abs(Date.now() / 1000 - t) <= 300) || seen.has(parts.n)) return false
  const digest = createHash('sha256').update(raw).digest('hex')
  const message = `${parts.t}\n${parts.n}\n${req.method}\n${req.headers.host}\n${path}\n${digest}`
  if (!verify(null, Buffer.from(message), key, Buffer.from(parts.sig, 'base64url'))) return false
  seen.add(parts.n)
  return true
}

/** A setup code as a hosted cell makes them: `frs_h_` and 32 base32 letters (sc-10901). Not from the contract (no
 * hosted example yet). */
function setupCode() {
  const letters = 'abcdefghijklmnopqrstuvwxyz234567'
  return `frs_h_${Array.from({ length: 32 }, () => letters[randomInt(letters.length)]).join('')}`
}

/** `/cells/v1/...`: the provisioner's API. `raw` is the body as sent, which the signature covers. */
export function api(req, path, raw) {
  const body = raw.length ? JSON.parse(raw.toString('utf8')) : {}
  requests.push({ method: req.method, path, body })
  if (!signed(req, path, raw)) {
    refused += 1
    return answer('error-unsigned', 'acme')
  }
  const sw = path.match(/^\/v1\/cells\/([^/]+)\/support-windows(?:\/([^/]+))?(\/close)?$/)
  if (sw) return support(req.method, sw[1], sw[2], Boolean(sw[3]), body)
  if (req.method === 'POST' && path === '/v1/cells') {
    if (!NAME.test(body.name ?? '')) {
      const ex = examples['error-create-bad-name']
      return { status: ex.status, body: { error: ex.body.error.replace('"Acme_1"', JSON.stringify(body.name)) } }
    }
    const c = cells.get(body.name)
    if (c && c.plane !== body.plane) return examples['error-create-name-taken']
    // Asking again for the same plane answers like the first time, as the README says
    if (!c) cells.set(body.name, { plane: body.plane, state: 'creating', reasons: [] })
    return { ...current(body.name), status: examples.create.status }
  }
  const m = path.match(/^\/v1\/cells\/([^/]+)(?:\/(suspend|resume|setup-code))?$/)
  if (!m || (req.method === 'GET') !== !m[2]) return { status: 404, body: { error: `no ${req.method} ${path}` } }
  const name = m[1]
  const c = cells.get(name)
  if (!c) return { status: examples['error-not-found'].status, body: examples['error-not-found'].body }
  if (!m[2]) return current(name)
  if (m[2] === 'setup-code') {
    if (c.state === 'ready') return { status: 409, body: { error: 'the plane is set up already' } }
    return { status: 200, body: { setup_code: setupCode() } }
  }
  if (!REASONS.includes(body.reason)) return examples['error-bad-reason']
  if (m[2] === 'suspend') {
    if (burst) return examples['error-burst']
    if (!c.reasons.includes(body.reason)) c.reasons.push(body.reason)
    const now = answer('suspend-accepted', name, { suspended_reasons: c.reasons })
    // The manager stops it within a health interval: the next answer says suspended
    if (c.state !== 'suspended') c.before = c.state
    c.state = 'suspended'
    return now
  }
  c.reasons = c.reasons.filter((r) => r !== body.reason)
  if (c.reasons.length) return answer('resume-another-reason-left', name, { suspended_reasons: c.reasons })
  const now = answer('resume-last-reason', name)
  // Started again once healthy: the next answer says it runs as before
  if (c.state === 'suspended') c.state = c.before ?? 'ready'
  return now
}

let windowCount = 0

/** Window `n`'s ID: `sw_` and 26 base32 letters, as the plane makes them. */
function windowId(n) {
  const letters = 'abcdefghijklmnopqrstuvwxyz234567'
  let tail = ''
  for (let rest = n; rest > 0; rest = Math.floor(rest / 32)) tail = letters[rest % 32] + tail
  return `sw_${tail.padStart(26, 'a')}`
}

/** A window from example `name`, about cell `cell`, with fields `change` over it. */
const windowFrom = (name, cell, change) => ({ ...answer(name, cell).body, ...change })

/** `/v1/cells/{name}/support-windows[/{id}[/close]]`: ask, list, read one, close one. */
function support(method, name, id, closing, body) {
  const c = cells.get(name)
  if (!c) return { status: examples['error-not-found'].status, body: examples['error-not-found'].body }
  c.windows ??= []
  const live = c.windows.find((w) => w.state === 'waiting' || w.state === 'open')
  if (method === 'POST' && !id) {
    if (live) return { status: examples['error-support-window-busy'].status, body: { ...answer('error-support-window-busy', name).body, window: live } }
    windowCount += 1
    const now = new Date().toISOString()
    const w = windowFrom('support-window-ask', name, { id: windowId(windowCount), asked_at: now })
    c.windows.unshift(w)
    return { status: examples['support-window-ask'].status, body: w }
  }
  if (method === 'GET' && !id) return { status: 200, body: { windows: c.windows } }
  const w = c.windows.find((x) => x.id === id)
  if (!w) return examples['error-support-window-not-found']
  if (method === 'GET' && !closing) return { status: 200, body: w }
  if (method !== 'POST' || !closing) return { status: 404, body: { error: `no ${method} on a window` } }
  const example = body.close ? 'support-window-close' : 'support-window-close-unsigned'
  const ex = examples[example].body
  Object.assign(w, { state: ex.state, decides: null, closed_at: new Date().toISOString(), closed_by: ex.closed_by })
  return { status: examples[example].status, body: w }
}

/** An owner approves cell `name`'s waiting window on their phone: it opens for its minutes from now. */
function approve(name) {
  const w = cells.get(name)?.windows?.find((x) => x.state === 'waiting')
  if (!w) throw new Error(`cell ${name} has no window waiting`)
  const now = Date.now()
  const open = examples['support-window-get-open'].body
  Object.assign(w, {
    state: open.state,
    decides: null,
    decided_at: new Date(now).toISOString(),
    opened_at: new Date(now).toISOString(),
    ends_at: new Date(now + w.minutes * 60_000).toISOString(),
  })
}

/** `POST /_fake/cells` from a test: `{name, state}` moves a cell on (`waiting`, `ready`, `failed`, `creating`),
 * `{name, gone: true}` makes the provisioner forget it, `{burst: true}` refuses suspensions as too many. */
export function control(b) {
  if (typeof b.burst === 'boolean') burst = b.burst
  if (!b.name) return
  if (b.gone) return void cells.delete(b.name)
  if (b.open) return approve(b.name)
  const c = cells.get(b.name)
  if (!c) throw new Error(`the fake provisioner has no cell ${b.name}`)
  c.state = b.state
}

/** `GET /_fake/cells`: the cells, every request the app made, and how many were refused as unsigned. */
export const state = () => ({ cells: Object.fromEntries(cells), requests, refused })
