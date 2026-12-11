// What a plane's card says when something goes wrong, seeded the way the cells sync and the lapse job record it
// (app/src/cells.rs, app/src/billing/lapse.rs): a plane that failed to start, one slow to start, one that stopped
// answering, and an organization that lapsed: warned with the date it stops, then stopped with the date its data
// goes, then running again once it pays. The provisioner's side of each (the calls, the emails) comes with the e2e
// fake provisioner; this is the customer's view of the states it leaves. Fixed dates keep the shots the same.
import { type Page, expect, test } from '@playwright/test'
import { endTrial, sql } from './seed'
import { signedIn } from './session'
import { shot } from './shots'

test.describe.configure({ mode: 'serial' })

const owner = 'pia@e2e.test'
const org = 'pia'

let page: Page

test.beforeAll(async ({ browser }) => {
  page = await signedIn(browser, owner)
  await sql(
    "INSERT INTO planes (pid, organization_id, name, region, state, sent_at) " +
      "SELECT gen_random_uuid(), id, 'pia-plane', 'eu', 'creating', now() FROM organizations WHERE slug = $1",
    [org],
  )
})

/** The plane's columns as the sync or the lapse job would leave them. */
async function plane(set: string) {
  await sql(`UPDATE planes SET ${set} WHERE name = 'pia-plane'`)
}

const card = () => page.getByRole('region', { name: 'Control plane' })

/** The organization's page, its card showing the plane at `host`: the name it's kept under until its cell publishes
 * an address of its own (sc-10918). */
async function open(host = 'pia-plane.fleetlayer.cloud') {
  await page.goto(`/${org}`)
  await expect(card().locator('.plane-host')).toHaveText(host)
}

test('a plane that failed to start says so, and that the team is on it', async () => {
  await plane("state = 'failed'")
  await open()
  await expect(card().getByText('Failed', { exact: true })).toBeVisible()
  await expect(card()).toContainText('It failed on our side. Our team has been alerted and is looking into it')
  await shot(page, 'plane-failed')
})

test('a plane slow to start, then one that stops answering, say the problem is ours', async () => {
  await plane("state = 'creating', problem = 'slow'")
  await open()
  await expect(card().getByText('Starting', { exact: true })).toBeVisible()
  await expect(card().getByRole('status')).toHaveText(
    'It’s taking longer than it should to start. Our team has been alerted and is looking into it.',
  )
  await shot(page, 'plane-slow')

  await plane("state = 'ready', problem = 'lost'")
  await open()
  await expect(card().getByRole('status')).toHaveText(
    'It isn’t answering because of a problem on our side. Our team has been alerted and is looking into it.',
  )
})

test('a lapsed organization is warned of the day its plane stops', async () => {
  await plane("state = 'ready', problem = NULL")
  await endTrial(org)
  await sql("UPDATE organizations SET lapsed_at = '2026-01-01T00:00:00Z' WHERE slug = $1", [org])
  await open()
  const warning = card().getByRole('alert')
  await expect(warning).toHaveText(
    'It stops on 8 January 2026: the organization has no paid plan. Choose a plan to keep it running.',
  )
  await expect(warning.getByRole('link', { name: 'Choose a plan' })).toHaveAttribute('href', `/${org}/billing`)
  await shot(page, 'plane-lapse-warned')
})

test('stopped for payment, it says when its data goes', async () => {
  await plane("state = 'suspended', unpaid_suspended_at = '2026-01-08T00:00:00Z', purge_at = '2026-02-07T00:00:00Z'")
  await open()
  await expect(card().getByText('Stopped', { exact: true })).toBeVisible()
  await expect(card()).toContainText(
    'It’s stopped because the organization has no paid plan. Its data is kept until 7 February 2026, then deleted. ' +
      'Choose a plan to start it again.',
  )
  await expect(card().getByRole('link', { name: 'Choose a plan' })).toHaveAttribute('href', `/${org}/billing`)
  await shot(page, 'plane-lapse-suspended')
})

test('once it pays and the plane is resumed, the card says it is running', async () => {
  await plane("state = 'ready', unpaid_suspended_at = NULL, purge_at = NULL")
  await sql("UPDATE organizations SET lapsed_at = NULL, trial_ends_at = now() + interval '7 days' WHERE slug = $1", [org])
  await open()
  await expect(card().getByText('Running', { exact: true })).toBeVisible()
  await expect(card().getByRole('alert')).toHaveCount(0)
  await expect(card()).not.toContainText('stop')
})

test('a plane its owner made the fleet key for, still on the default rules, asks for rules of its own (sc-11257)', async () => {
  const id = `fk_${'a'.repeat(26)}`
  // Its cell publishes its address (sc-10918): the commands use that one
  await plane(
    `state = 'ready', plane_id = '${id}', waiting_for_owner = false, has_root = true, own_policy = false, ` +
      `api_url = 'https://pia-plane.example.com'`,
  )
  await open('pia-plane.example.com')
  const rules = card().getByRole('region', { name: 'Your rules' })
  await expect(rules).toContainText('Your plane uses the default rules')
  await expect(rules).toContainText('key-log check --url https://pia-plane.example.com --no-witnesses')
  await expect(rules).toContainText('sign-policy --url https://pia-plane.example.com --policy policy.yaml')
  await expect(rules).toContainText('without witnesses')
  await shot(page, 'plane-default-rules')
  // Once the sync records the owner's signed rules, the card asks nothing more
  await plane('own_policy = true')
  await open('pia-plane.example.com')
  await expect(card().getByText('Running', { exact: true })).toBeVisible()
  await expect(card().getByRole('region', { name: 'Your rules' })).toHaveCount(0)
})
