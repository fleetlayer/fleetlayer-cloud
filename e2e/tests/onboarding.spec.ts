// Getting started with FLEETLAYER_ONBOARDING on (app/src/planes.rs, the start page): an admin chooses where the
// control plane runs. Hosted keeps a name at `<name>.fleetlayer.cloud`, checked as it's typed; self-hosted stops the
// offer, and can be changed back. The trial includes one hosted plane per person, not per organization (sc-10757): a
// second organization in the same trial is refused with the reason, a plane deleted after the provisioner had it still
// counts, and a subscription lifts the rule. An organization whose trial is over gets no plane until it has a plan.
// Nothing runs the cells sync here (provisioner.spec.ts does), so a plane asked for stays "Name kept".
import { type Page, expect, test } from '@playwright/test'
import { endTrial, sql } from './seed'
import { signedIn } from './session'
import { shot } from './shots'

test.describe.configure({ mode: 'serial' })

const owner = 'orla@e2e.test'
const second = { name: 'Orla Two', slug: 'orla-two' }
const trialRefusal = 'Your trial includes one hosted plane, and orla has it. Choose a plan here to add another.'

let page: Page

test.beforeAll(async ({ browser }) => {
  page = await signedIn(browser, owner)
})

async function start(slug: string) {
  await page.goto(`/${slug}/start`)
  await expect(page.getByRole('heading', { name: 'Where should your control plane run?' })).toBeVisible()
}

/** Types a plane's name and waits for its check. */
async function name(typed: string, hint: string | RegExp) {
  await page.getByLabel('Name').fill(typed)
  await expect(page.locator('.plane-form')).toContainText(hint)
}

const keep = () => page.getByRole('button', { name: 'Keep this name' })

test('hosted is offered first; the name is tidied and checked as it is typed', async () => {
  await start('orla')
  await expect(page.getByRole('radio', { name: /Hosted/ })).toBeChecked()
  // Each screen has a title of its own, with the organization's name
  await expect(page).toHaveTitle(/^Get started · .+ · Fleetlayer$/)
  await name('Admin', 'that name is reserved')
  await name('a', 'a name is 3 to 40 characters')
  await name('Orla Team', 'Available.')
  await expect(page.getByLabel('Name')).toHaveValue('orla-team')
  await expect(page.getByText('.fleetlayer.cloud')).toBeVisible()
  await shot(page, 'start-hosted')
})

test('asking for a hosted plane keeps its name', async () => {
  await keep().click()
  await expect(page.getByText('Name kept')).toBeVisible()
  await expect(page.getByText('orla-team.fleetlayer.cloud')).toBeVisible()
  // The run has a provisioner (the fake), so hosted planes start: the card says so (sc-10922)
  await expect(page.getByText('We’re starting it now. This page updates when it’s running.')).toBeVisible()
  await shot(page, 'plane-requested')

  // Taken now, for anyone else
  await start('orla')
  const res = await page.request.get('/api/ui/plane-names/orla-team', { headers: { accept: 'application/json' } })
  expect((await res.json()).available).toBe(false)
})

test('a second organization in the same trial is refused its own plane, with the reason', async () => {
  await page.goto('/?all=1')
  await page.getByRole('button', { name: 'New organization' }).click()
  await page.getByLabel('Name').fill(second.name)
  await page.getByRole('button', { name: 'Create organization' }).click()
  await expect(page).toHaveURL(new RegExp(`/${second.slug}$`))

  await start(second.slug)
  await name('orla-two', 'Available.')
  await keep().click()
  const refusal = page.getByRole('alert').filter({ hasText: trialRefusal })
  await expect(refusal).toBeVisible()
  await expect(refusal.getByRole('link', { name: 'Choose a plan' })).toHaveAttribute('href', `/${second.slug}/billing`)
  await shot(page, 'start-trial-plane-taken')
})

test('a plane deleted after the provisioner had it still counts', async () => {
  // The provisioner's deletion, which nothing here can do: the plane was sent, then deleted
  await sql("UPDATE planes SET sent_at = now(), deleted_at = now() WHERE name = 'orla-team'")
  await start(second.slug)
  await name('orla-two', 'Available.')
  await keep().click()
  await expect(page.getByRole('alert').filter({ hasText: trialRefusal })).toBeVisible()
})

test('a subscription lifts the rule for its organization', async () => {
  await page.goto(`/${second.slug}/billing`)
  await page.getByRole('listitem').filter({ hasText: 'Solo' }).getByRole('button', { name: 'Choose' }).click()
  await page.getByRole('button', { name: 'Pay with card 4242' }).click()
  await expect(page.locator('.usage-panel').getByText('Solo', { exact: true })).toBeVisible()

  await start(second.slug)
  await name('orla-two', 'Available.')
  await keep().click()
  await expect(page.getByText('orla-two.fleetlayer.cloud')).toBeVisible()
  await expect(page.getByText('Name kept')).toBeVisible()
})

test('staff release a name nothing runs behind, after confirming, and anyone can take it again', async ({ browser }) => {
  const staff = await signedIn(browser, 'staff@e2e.test')
  await staff.goto('/staff')
  const row = (address: string) => staff.getByRole('row').filter({ hasText: address })
  // Sent to the provisioner (then deleted), so not for staff to release
  await expect(row('orla-team.fleetlayer.cloud')).toHaveCount(1)
  await expect(row('orla-team.fleetlayer.cloud').getByRole('button', { name: 'Release' })).toHaveCount(0)
  await expect(row('orla-two.fleetlayer.cloud').getByRole('button', { name: 'Release' })).toBeVisible()

  staff.once('dialog', (d) => void d.dismiss())
  await row('orla-two.fleetlayer.cloud').getByRole('button', { name: 'Release' }).click()
  await expect(row('orla-two.fleetlayer.cloud')).toHaveCount(1)
  staff.once('dialog', (d) => {
    expect(d.message()).toBe('Release orla-two.fleetlayer.cloud? Orla Two loses the name and anyone can take it.')
    void d.accept()
  })
  await row('orla-two.fleetlayer.cloud').getByRole('button', { name: 'Release' }).click()
  await expect(row('orla-two.fleetlayer.cloud')).toHaveCount(0)

  const res = await page.request.get('/api/ui/plane-names/orla-two', { headers: { accept: 'application/json' } })
  expect((await res.json()).available).toBe(true)
  await page.goto(`/${second.slug}`)
  await expect(page.getByRole('link', { name: 'Get started' })).toBeVisible()
})

test('self-hosted stops the offer, and hosted can be chosen again', async ({ browser }) => {
  page = await signedIn(browser, 'sela@e2e.test')
  await start('sela')
  // The card is what's clicked: its radio is hidden under it
  await page.locator('label.radio-card').filter({ hasText: 'Self-hosted' }).click()
  await expect(page.getByRole('radio', { name: /Self-hosted/ })).toBeChecked()
  await expect(page.getByRole('link', { name: 'Open the guide' })).toHaveAttribute(
    'href',
    'https://fleetlayer.ai/docs/getting-started/',
  )
  await shot(page, 'start-self-hosted')
  await page.getByRole('button', { name: 'I run my own' }).click()
  await expect(page).toHaveURL(/\/sela$/)

  await start('sela')
  await expect(page.getByRole('heading', { name: 'You run your own control plane' })).toBeVisible()
  await shot(page, 'start-runs-its-own')
  await page.getByRole('button', { name: 'Choose hosted instead' }).click()
  await expect(page.getByRole('radio', { name: /Hosted/ })).toBeChecked()
})

test('after the trial, a plane waits for a plan', async () => {
  await endTrial('sela')
  await start('sela')
  await name('sela-team', 'Available.')
  await keep().click()
  const refusal = page.getByRole('alert').filter({
    hasText: "the organization's trial is over: choose a plan on the billing page first",
  })
  await expect(refusal).toBeVisible()
  await expect(refusal.getByRole('link', { name: 'Choose a plan' })).toBeVisible()
})
