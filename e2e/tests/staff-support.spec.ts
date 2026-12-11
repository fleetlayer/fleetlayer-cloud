// Support access windows in the staff console (sc-10773, app/src/support_staff.rs, the staff support page): a staff
// member pastes the ask their own machine signed (`fleetlayer support ask --print`), the app relays it to the cell
// provisioner, the plane's owner approves it on their phone, and the staff member closes it early, signed or unsigned.
// The pastes are the provisioner contract's examples (app/tests/provisioner-contract/support-window-*.json) moved to
// this run's cell: their certificate names a fixed staff pid, which the signed-in staff member is given, and runs to
// January 2027. The app checks who and what a paste names; the plane checks the signatures, so the fake doesn't.
import { readFileSync } from 'node:fs'
import { type Page, expect, test } from '@playwright/test'
import { approveWindow, cell, syncCells } from './cells'
import { sql } from './seed'
import { signedIn } from './session'
import { shot } from './shots'

test.describe.configure({ mode: 'serial' })

const owner = 'suki@e2e.test'
const plane = 'suki-hq'

/** A signed object as the staff command prints it. */
type Signed = { payload: Record<string, unknown>; kid: string; sig: string }

/** Example `name`'s request body, about this run's cell, as the staff command prints it. */
function printed(name: string, change: (body: Record<string, Signed>) => void = () => {}): string {
  const file = new URL(`../../app/tests/provisioner-contract/${name}.json`, import.meta.url)
  const body = JSON.parse(readFileSync(file, 'utf8').replaceAll('"acme"', JSON.stringify(plane))).request.body
  change(body)
  return JSON.stringify(body, null, 2)
}

let staff: Page
const rows = () => staff.getByRole('region', { name: 'Support windows' }).getByRole('row')
const ask = async (text: string) => {
  await staff.getByRole('textbox', { name: 'What it printed' }).fill(text)
  await staff.getByRole('button', { name: 'Ask the owner' }).click()
}

test.beforeAll(async ({ browser }) => {
  // The owner's hosted plane, sent to the provisioner and set up (so it has a plane ID to read)
  const page = await signedIn(browser, owner)
  await page.goto('/suki/start')
  await page.getByLabel('Name').fill(plane)
  await expect(page.locator('.plane-form')).toContainText('Available.')
  await page.getByRole('button', { name: 'Keep this name' }).click()
  await expect(page.getByText('Name kept')).toBeVisible()
  await syncCells()
  await cell(plane, { state: 'ready' })
  await syncCells()

  // The staff member the examples' certificate names
  const cert: string = JSON.parse(printed('support-window-ask')).certificate.payload.staff
  // Made by a first sign-in, given the pid, then signed in again: the session names the user by their pid
  await (await signedIn(browser, 'sam@e2e.test')).context().close()
  await sql(`UPDATE users SET staff = true, pid = '${cert}'::uuid WHERE email = 'sam@e2e.test'`)
  staff = await signedIn(browser, 'sam@e2e.test')
})

test('staff reach a sent plane’s support page from the sign-ups list, with the command to sign an ask', async () => {
  await staff.goto('/staff')
  // A running plane shows at the address its cell publishes (sc-10918)
  await staff.getByRole('row').filter({ hasText: `${plane}.example.com` }).getByRole('link', { name: 'Support' }).click()
  await expect(staff.getByRole('heading', { name: `Support for ${plane}.example.com` })).toBeVisible()
  await expect(staff.getByText(`fleetlayer support ask --cell ${plane} --plane fp_abcdefghijklmnopqrstuvwxyz`)).toBeVisible()
  await expect(staff.getByText('No windows asked for on this plane')).toBeVisible()
})

test('a paste that names another staff member or another plane is refused before anything is sent', async () => {
  await ask(printed('support-window-ask', (b) => (b.certificate.payload.staff = '00000000-0000-4000-8000-000000000000')))
  await expect(staff.getByText("this certificate is another staff member's: ask with your own")).toBeVisible()
  await ask(printed('support-window-ask', (b) => (b.ask.payload.cell = 'someone-else')))
  await expect(staff.getByText(/this ask is for another plane: run the command with --cell suki-hq/)).toBeVisible()
  await ask('not what the command printed')
  await expect(staff.getByText('paste exactly what `fleetlayer support ask --print` printed')).toBeVisible()
})

test('an ask goes to the owner’s phone; once approved it’s open, and a signed close ends it', async () => {
  await ask(printed('support-window-ask'))
  await expect(staff.getByText('Waiting: an owner of the plane, in the Fleetlayer app on their phone decides.')).toBeVisible()
  await expect(rows().filter({ hasText: 'sc-1234' })).toContainText('waiting')

  // One window at a time: the plane refuses a second while one waits
  await ask(printed('support-window-ask'))
  await expect(staff.getByText('a window is already open or waiting for this cell')).toBeVisible()

  // The owner approves on their phone; the row follows it within a few seconds
  await approveWindow(plane)
  const live = rows().filter({ hasText: 'sc-1234' }).first()
  await expect(live).toContainText('open', { timeout: 15_000 })
  // Afresh for the shots: no paste or refusal left over from the asks above
  await staff.reload()
  await live.getByRole('button', { name: 'Close…' }).click()
  await expect(staff.getByText(/fleetlayer support close --plane fp_abcdefghijklmnopqrstuvwxyz --window sw_/)).toBeVisible()
  // The "When" cell says until when it's open: a date, which differs every run
  await shot(staff, 'staff-support-close', [live.locator('td.num').first()])

  const window = (await staff.getByText(/--window sw_/).innerText()).match(/sw_[a-z2-7]{26}/)?.[0] ?? ''
  await staff.getByRole('textbox', { name: 'What the close printed' }).fill(printed('support-window-close', (b) => (b.close.payload.window = window)))
  await staff.getByRole('button', { name: 'Close it', exact: true }).click()
  await expect(rows().filter({ hasText: 'sc-1234' }).first()).toContainText('closed')
  await expect(staff.getByRole('button', { name: 'Close…' })).toHaveCount(0)
  await staff.reload()
  await expect(rows().filter({ hasText: 'sc-1234' }).first()).toContainText('closed')
  await shot(staff, 'staff-support', [rows().filter({ hasText: 'sc-1234' }).first().locator('td.num').first()])
})

test('a close that can’t wait for a signature goes unsigned, after confirming', async () => {
  await ask(printed('support-window-ask'))
  // The ask has reached the plane before the owner can approve it
  await expect(rows().filter({ hasText: 'waiting' })).toHaveCount(1)
  await approveWindow(plane)
  const live = rows().filter({ hasText: 'open' }).first()
  await expect(live).toBeVisible({ timeout: 15_000 })
  await live.getByRole('button', { name: 'Close…' }).click()
  staff.once('dialog', (d) => {
    expect(d.message()).toBe('Close it without your signature? The plane records an unsigned close.')
    void d.accept()
  })
  await staff.getByRole('button', { name: 'Close unsigned' }).click()
  await expect(rows().filter({ hasText: 'open' })).toHaveCount(0)
  const audited = await sql<{ signed: boolean }>(
    "SELECT (arguments->>'signed')::boolean AS signed FROM admin_audit WHERE tool = 'support.close' ORDER BY id",
  )
  expect(audited.map((a) => a.signed)).toEqual([true, false])
})
