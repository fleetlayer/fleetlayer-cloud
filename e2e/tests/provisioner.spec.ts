// A hosted plane against the fake cell provisioner (e2e/fakes/cells.mjs), which answers from the provisioner's own
// contract examples and checks every request's signature: the cells sync (app/src/cells.rs) asks for a plane once its
// name is kept, follows it as it starts, waits for its owner, gets a setup code and runs, and notices a cell that
// failed or was lost; the lapse job (app/src/billing/lapse.rs) suspends a lapsed organization's cell and resumes it
// once the organization is in good standing again. Each organization has an owner of its own, since the trial's one
// hosted plane is per person.
import { type Browser, type Page, expect, test } from '@playwright/test'
import { cell, cells, runLapses, syncCells } from './cells'
import { emailTo, emailsTo, linkTo } from './mail'
import { endTrial, sql } from './seed'
import { signedIn } from './session'
import { shot } from './shots'

test.describe.configure({ mode: 'serial' })

/** Owner `slug@e2e.test` keeps the name `<slug>-hq` for organization `slug`'s plane; their signed-in page. */
async function keepName(browser: Browser, slug: string): Promise<Page> {
  const page = await signedIn(browser, `${slug}@e2e.test`)
  await page.goto(`/${slug}/start`)
  await page.getByLabel('Name').fill(`${slug}-hq`)
  await expect(page.locator('.plane-form')).toContainText('Available.')
  await page.getByRole('button', { name: 'Keep this name' }).click()
  await expect(page.getByText('Name kept')).toBeVisible()
  return page
}

const card = (page: Page) => page.getByRole('region', { name: 'Control plane' })

/** The organization's page after a sync, its card showing the pill `pill`. */
async function synced(page: Page, slug: string, pill: string) {
  await syncCells()
  await page.goto(`/${slug}`)
  await expect(card(page).getByText(pill, { exact: true })).toBeVisible()
}

test.afterAll(async () => {
  // Every request the app made carried its signature, as the provisioner requires
  expect((await cells()).refused).toBe(0)
})

let rhea: Page

test('a plane asked for is sent to the provisioner, starts, waits for its owner, and runs once set up', async ({
  browser,
}) => {
  rhea = await keepName(browser, 'rhea')
  const [{ pid }] = await sql<{ pid: string }>("SELECT pid::text AS pid FROM planes WHERE name = 'rhea-hq'")
  await synced(rhea, 'rhea', 'Starting')
  const asked = (await cells()).requests.filter((r) => r.method === 'POST' && r.path === '/v1/cells')
  expect(asked[asked.length - 1]?.body).toEqual({ name: 'rhea-hq', region: 'eu', plane: pid })
  await expect(card(rhea)).toContainText('It’s starting.')
  await shot(rhea, 'plane-starting')

  await cell('rhea-hq', { state: 'waiting' })
  await synced(rhea, 'rhea', 'Waiting for you')
  // Once it runs, the card shows and hands out the address its cell publishes, not one built from its name (sc-10918)
  await expect(card(rhea).locator('.plane-host')).toHaveText('rhea-hq.example.com')
  await expect(card(rhea)).toContainText('fleetlayer plane root init --url https://rhea-hq.example.com --kit-out')
  await expect(card(rhea)).toContainText('https://rhea-hq.hooks.example.com')
  await rhea.getByRole('button', { name: 'Get a setup code' }).click()
  const code = card(rhea).locator('.setup-code .mono')
  await expect(code).toHaveText(/^frs_h_[a-z2-7]{32}$/)
  await expect(rhea.getByRole('button', { name: 'Get another setup code' })).toBeVisible()
  expect((await cells()).requests.some((r) => r.path === '/v1/cells/rhea-hq/setup-code')).toBe(true)
  // The code and the time it works from differ every run
  await shot(rhea, 'plane-setup-code', [code, card(rhea).getByText(/It works from/)])

  await cell('rhea-hq', { state: 'ready' })
  await synced(rhea, 'rhea', 'Running')
  await expect(card(rhea)).toContainText('Plane ID fp_abcdefghijklmnopqrstuvwxyz')
  await expect(card(rhea).locator('svg title')).toHaveText(
    'QR code for https://rhea-hq.example.com/#plane=fp_abcdefghijklmnopqrstuvwxyz',
  )
  await expect(card(rhea).getByRole('link', { name: 'https://rhea-hq.dash.example.com' })).toBeVisible()
  await expect(card(rhea).getByRole('link', { name: 'Pair a browser' })).toHaveAttribute(
    'href',
    'https://rhea-hq.dash.example.com/_/browser',
  )
  await expect(card(rhea).getByRole('button', { name: /setup code/ })).toHaveCount(0)
  await shot(rhea, 'plane-running')
})

test('a cell that fails tells the admins once, and the card says the team is on it', async ({ browser }) => {
  const page = await keepName(browser, 'sol')
  await synced(page, 'sol', 'Starting')
  await cell('sol-hq', { state: 'failed' })
  await synced(page, 'sol', 'Failed')
  await expect(card(page)).toContainText('It failed on our side. Our team has been alerted')
  const email = await emailTo('sol@e2e.test', 'hosted plane has a problem')
  expect(email.text).toContain('sol-hq.fleetlayer.cloud failed on our side')
  // The next sync finds it still failed: no second email
  await syncCells()
  expect(await emailsTo('sol@e2e.test', 'hosted plane has a problem')).toHaveLength(1)
})

test('a cell lost while it started is asked for again; one lost after it ran is a problem on our side', async ({
  browser,
}) => {
  const page = await keepName(browser, 'tam')
  await synced(page, 'tam', 'Starting')
  const creates = async () =>
    (await cells()).requests.filter((r) => r.path === '/v1/cells' && r.body.name === 'tam-hq').length
  expect(await creates()).toBe(1)
  await cell('tam-hq', { gone: true })
  await synced(page, 'tam', 'Starting')
  expect(await creates()).toBe(2)

  await cell('tam-hq', { state: 'ready' })
  await synced(page, 'tam', 'Running')
  await cell('tam-hq', { gone: true })
  await syncCells()
  await page.reload()
  await expect(card(page).getByRole('status')).toHaveText(
    'It isn’t answering because of a problem on our side. Our team has been alerted and is looking into it.',
  )
  expect(await creates()).toBe(2)
})

test('a lapsed organization’s plane is suspended through the provisioner, warned before its data goes, and resumed once it pays', async () => {
  await endTrial('rhea')
  await runLapses()
  await emailTo('rhea@e2e.test', 'hosted plane stops on')
  await rhea.reload()
  await expect(card(rhea).getByRole('alert')).toContainText('the organization has no paid plan')
  expect((await cells()).cells['rhea-hq'].state).toBe('ready')

  // A week later
  await sql("UPDATE organizations SET lapsed_at = now() - interval '8 days' WHERE slug = 'rhea'")
  await runLapses()
  const suspended = (await cells()).cells['rhea-hq']
  expect(suspended).toMatchObject({ state: 'suspended', reasons: ['unpaid'] })
  await emailTo('rhea@e2e.test', 'hosted plane is suspended')
  await synced(rhea, 'rhea', 'Stopped')
  await expect(card(rhea)).toContainText('It’s stopped because the organization has no paid plan.')

  // Its data goes in five days: the admins hear once, and the email leads back to the plan
  await sql("UPDATE planes SET purge_at = now() + interval '5 days' WHERE name = 'rhea-hq'")
  await runLapses()
  await runLapses()
  const soon = await emailTo('rhea@e2e.test', 'hosted plane will be deleted on')
  // A suspended cell publishes no address of its own, so the plane goes by the name it's kept under
  expect(soon.text).toContain('rhea-hq.fleetlayer.cloud')
  expect(soon.text).toContain("that can't be undone")
  expect(await emailsTo('rhea@e2e.test', 'hosted plane will be deleted on')).toHaveLength(1)

  // It pays through Checkout from that link: the lapse job lifts the suspension, and the cell runs
  await rhea.goto(linkTo(soon, '/rhea/billing'))
  await rhea.locator('.plans').getByRole('button', { name: 'Subscribe' }).click()
  await rhea.getByRole('button', { name: 'Pay with card 4242' }).click()
  await expect(rhea).toHaveURL(/\/rhea\/billing\?checkout=success$/)
  await expect(rhea.locator('.usage-panel').getByText('Fleetlayer Cloud', { exact: true })).toBeVisible()
  await runLapses()
  expect((await cells()).cells['rhea-hq']).toMatchObject({ state: 'ready', reasons: [] })
  const resumes = (await cells()).requests.filter((r) => r.path === '/v1/cells/rhea-hq/resume')
  expect(resumes.map((r) => r.body)).toEqual([{ reason: 'unpaid' }])
  await synced(rhea, 'rhea', 'Running')
  await expect(card(rhea).getByRole('alert')).toHaveCount(0)
})
