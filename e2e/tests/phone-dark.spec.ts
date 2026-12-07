// Every customer-facing page at a phone's width (390 px) and in the dark theme, each with its accessibility check
// (`shot` runs axe) and a screenshot: the other specs see them only on a light desktop. The pages are a fresh account's
// own, so nothing in them depends on the specs before.
import { type Browser, type Page, expect, test } from '@playwright/test'
import { signedIn } from './session'
import { shot } from './shots'

// An address no other spec uses: an invitation sent to it elsewhere would show here as a banner
const owner = 'pippa@e2e.test'
const org = 'pippa'

/** The pages, and (signed in) the heading that shows each has loaded. */
const signedOut: [string, string][] = [
  ['waitlist', '/'],
  ['login', '/login'],
]
const signedInPages: [string, string, string][] = [
  ['orgs', '/?all=1', 'Organizations'],
  ['org', `/${org}`, org],
  ['billing', `/${org}/billing`, 'Billing'],
  ['start', `/${org}/start`, 'Where should your control plane run?'],
  ['account', '/account', 'Account'],
  ['device', '/device', 'Sign in the CLI'],
]

type Look = { suffix: string; viewport: { width: number; height: number }; colorScheme: 'light' | 'dark' }
const looks: Look[] = [
  { suffix: 'phone', viewport: { width: 390, height: 844 }, colorScheme: 'light' },
  { suffix: 'dark', viewport: { width: 1280, height: 800 }, colorScheme: 'dark' },
]

async function open(browser: Browser, look: Look, signIn: boolean): Promise<Page> {
  const page = signIn
    ? await signedIn(browser, owner)
    : await (await browser.newContext()).newPage()
  await page.setViewportSize(look.viewport)
  await page.emulateMedia({ colorScheme: look.colorScheme })
  return page
}

for (const look of looks) {
  test(`signed out, ${look.suffix}`, async ({ browser }) => {
    const page = await open(browser, look, false)
    for (const [name, path] of signedOut) {
      await page.goto(path)
      await expect(page.getByRole('heading', { level: 1 }).first()).toBeVisible()
      await shot(page, `${name}-${look.suffix}`)
    }
  })

  test(`signed in, ${look.suffix}`, async ({ browser }) => {
    const page = await open(browser, look, true)
    for (const [name, path, heading] of signedInPages) {
      await page.goto(path)
      await expect(page.getByRole('heading', { name: heading, level: 1 })).toBeVisible()
      // The billing page's trial dates move with the clock: masked, as in billing.spec.ts
      const dates = name === 'billing' ? [page.locator('.usage-panel > .muted').nth(1), page.locator('.plans .hint').filter({ hasText: /trial ends/ })] : []
      await shot(page, `${name}-${look.suffix}`, dates)
    }
  })
}
