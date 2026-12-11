// The fake cell provisioner (e2e/fakes/cells.mjs) and the app's jobs that talk to it, for the tests: nothing runs the
// schedule on its own in the end-to-end run, so a test runs a job when it wants its step to happen.
import { execFile } from 'node:child_process'
import { promisify } from 'node:util'

const fakes = process.env.E2E_FAKES_URL ?? 'http://127.0.0.1:5161'

/** A cell as the fake keeps it, and a request the app made. */
export interface Cell {
  plane: string
  state: 'creating' | 'waiting' | 'ready' | 'failed' | 'suspended'
  reasons: string[]
}
export interface CellRequest {
  method: string
  path: string
  body: Record<string, unknown>
}

/** The fake's cells, every request the app has made to it, and how many it refused as not signed by the app. */
export async function cells(): Promise<{ cells: Record<string, Cell>; requests: CellRequest[]; refused: number }> {
  const res = await fetch(`${fakes}/_fake/cells`)
  if (!res.ok) throw new Error(`the fake provisioner answered ${res.status}: is scripts/ci/e2e running it?`)
  return await res.json()
}

/** Move cell `name` on as the cluster would (`waiting` for its owner, `ready` once set up, `failed`, `creating`), or
 * make the provisioner forget it (`gone`). */
export async function cell(name: string, change: { state: Cell['state'] } | { gone: true }) {
  const res = await fetch(`${fakes}/_fake/cells`, { method: 'POST', body: JSON.stringify({ name, ...change }) })
  if (!res.ok) throw new Error(`the fake provisioner refused the change to ${name}: ${await res.text()}`)
}

/** An owner approves cell `name`'s waiting support window on their phone: it opens. */
export async function approveWindow(name: string) {
  const res = await fetch(`${fakes}/_fake/cells`, { method: 'POST', body: JSON.stringify({ name, open: true }) })
  if (!res.ok) throw new Error(`the fake provisioner couldn't open ${name}'s window: ${await res.text()}`)
}

/** Run one of the app's commands with the run's settings (scripts/ci/e2e passes the app as E2E_APP_BIN). */
async function app(...args: string[]) {
  const bin = process.env.E2E_APP_BIN
  if (!bin) throw new Error('E2E_APP_BIN is unset: run the tests through scripts/ci/e2e, which sets it')
  await promisify(execFile)(bin, args, { timeout: 60_000 })
}

/** The scheduled jobs due this minute, the cells sync among them (every minute): it asks the provisioner for planes
 * asked for and records what it says of the rest. */
export const syncCells = () => app('schedule:run')

/** The hourly lapse job now: warn, suspend, warn before the data goes, resume. */
export const runLapses = () => app('planes:lapses')

/** Every scheduled job due this minute, as the scheduler would run it: the cells sync and the seats among them. */
export const runScheduled = () => app('schedule:run')

/** The hourly trial emails job now: "ends in N days" and "is over", each once per organization and trial end. */
export const runTrialNotices = () => app('billing:trial-notices')
