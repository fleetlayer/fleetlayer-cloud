// Signing in with a link by email (app/src/auth/email_login.rs): asking for one, the email, the page the link opens,
// and what happens to a link used twice, one never sent, one past its time, an address that isn't one, an address
// without an account while sign-ups are closed, and too many tries. The emails come from the fake Postmark (e2e/fakes).
import { type APIRequestContext, type Page, expect, test } from '@playwright/test'
import { emailTo, emailsTo, linkTo } from './mail'
import { acceptTerms, expireSignInLinks } from './seed'
import { shot } from './shots'

/** An account for `email`, made through the development sign-in in a context of its own (the page stays signed out). */
async function account(request: APIRequestContext, email: string) {
  const res = await request.post('/auth/dev-login', { data: { email, terms: false } })
  expect(res.ok(), `dev-login answered ${res.status()}`).toBeTruthy()
}

/** Ask for a link on the server's sign-in page. */
async function askForLink(page: Page, email: string) {
  await page.goto('/login')
  await page.getByLabel('Email', { exact: true }).fill(email)
  await page.getByRole('button', { name: 'Email me a sign-in link' }).click()
}

// sc-10760: someone else's link, sent to trick a person into the sender's account, warns before it signs in
test('a link opened in another browser than the one that asked for it warns first', async ({ page, request, browser }) => {
  const grace = 'other-browser@e2e.test'
  await account(request, grace)
  await askForLink(page, grace)
  const link = linkTo(await emailTo(grace, 'Your Fleetlayer sign-in link'), '/auth/email/sign-in')

  const other = await browser.newContext({ baseURL: test.info().project.use.baseURL })
  try {
    const elsewhere = await other.newPage()
    await elsewhere.goto(link)
    await expect(elsewhere.getByRole('alert')).toContainText(
      `This link was asked for in another browser. Only sign in if you asked for it, for ${grace}`,
    )
    await shot(elsewhere, 'email-sign-in-link-other-browser')
  } finally {
    await other.close()
  }
})

test('someone with an account signs in with a link by email, once', async ({ page, request }) => {
  const ada = 'ada@e2e.test'
  await account(request, ada)

  await askForLink(page, ada)
  await expect(page.getByRole('heading', { name: 'Check your inbox' })).toBeVisible()
  await expect(page.getByText(`If ${ada} has an account or an invitation`)).toBeVisible()
  await shot(page, 'email-sign-in-sent')

  const email = await emailTo(ada, 'Your Fleetlayer sign-in link')
  expect(email.text).toContain('It works once, for 15 minutes.')
  const link = linkTo(email, '/auth/email/sign-in')
  await page.setContent(email.html.replace(/href="[^"]*"/g, 'href="#"'))
  await shot(page, 'email-sign-in-email')

  // The link opens a page with a button, because mail scanners follow links: opening it signs nobody in
  await page.goto(link)
  await expect(page.getByRole('heading', { name: 'Sign in to Fleetlayer' })).toBeVisible()
  await expect(page.getByText(`Sign in as ${ada}.`)).toBeVisible()
  // This browser asked for it, so no warning
  await expect(page.getByText('asked for in another browser')).toHaveCount(0)
  await shot(page, 'email-sign-in-link')
  const signedOut = await page.request.get('/api/ui/me', { headers: { accept: 'application/json' } })
  expect(signedOut.status()).toBe(401)

  await page.getByRole('button', { name: 'Sign in' }).click()
  // A new account accepts the terms first (sc-10775)
  await expect(page.getByRole('heading', { name: 'Before you start' })).toBeVisible()
  await shot(page, 'terms')
  await acceptTerms(page)
  // A new account has an organization of its own, which `/` opens
  await expect(page).toHaveURL(/\/ada$/)
  await expect(page.getByRole('heading', { name: 'ada', level: 1 })).toBeVisible()
  const me = await page.request.get('/api/ui/me')
  expect(me.status()).toBe(200)
  expect((await me.json()).user.email).toBe(ada)

  // Used once, it's gone: in another browser, and in this one
  await page.context().clearCookies()
  await page.goto(link)
  await expect(page.getByRole('heading', { name: "This link doesn't work any more" })).toBeVisible()
  await shot(page, 'email-sign-in-link-used')
  await page.getByRole('link', { name: 'Ask for a new one' }).click()
  await expect(page).toHaveURL(/\/login$/)
})

test('a link that was never sent opens the same page as a used one', async ({ page }) => {
  for (const t of ['not-a-real-token', '', 'x'.repeat(101)]) {
    const res = await page.goto(`/auth/email/sign-in?t=${t}`)
    expect(res?.status()).toBe(404)
    await expect(page.getByRole('heading', { name: "This link doesn't work any more" })).toBeVisible()
  }
})

test('a link past its 15 minutes no longer works', async ({ page, request }) => {
  const eve = 'eve@e2e.test'
  await account(request, eve)
  await askForLink(page, eve)
  const link = linkTo(await emailTo(eve, 'Your Fleetlayer sign-in link'), '/auth/email/sign-in')
  await expireSignInLinks(eve)
  const res = await page.goto(link)
  expect(res?.status()).toBe(404)
  await expect(page.getByRole('heading', { name: "This link doesn't work any more" })).toBeVisible()
})

test('an address that isn’t one is refused, with the form to try again', async ({ page }) => {
  // The browser's own check passes `a@b`; the server's wants a dot in the domain
  await askForLink(page, 'a@b')
  await expect(page.getByText("That doesn't look like an email address.")).toBeVisible()
  // What they typed stays, to correct
  await expect(page.getByLabel('Email', { exact: true })).toHaveValue('a@b')
  await expect(page.getByRole('button', { name: 'Email me a sign-in link' })).toBeVisible()
  await shot(page, 'email-sign-in-invalid')
})

test('an address without an account gets the same answer and no email while sign-ups are closed', async ({
  page,
  request,
}) => {
  const nobody = 'nobody@e2e.test'
  await askForLink(page, nobody)
  await expect(page.getByRole('heading', { name: 'Check your inbox' })).toBeVisible()
  await expect(page.getByText(`If ${nobody} has an account or an invitation`)).toBeVisible()

  // Emails go out in order: once a later one has arrived, none went to nobody
  const bea = 'bea@e2e.test'
  await account(request, bea)
  await askForLink(page, bea)
  await emailTo(bea, 'Your Fleetlayer sign-in link')
  expect(await emailsTo(nobody)).toHaveLength(0)
})

test('a fourth link for one address within ten minutes is refused', async ({ page }) => {
  const cleo = 'cleo@e2e.test'
  for (let i = 0; i < 3; i++) {
    await askForLink(page, cleo)
    await expect(page.getByRole('heading', { name: 'Check your inbox' })).toBeVisible()
  }
  const refused = page.waitForResponse((r) => r.url().endsWith('/auth/email') && r.request().method() === 'POST')
  await askForLink(page, cleo)
  const res = await refused
  expect(res.status()).toBe(429)
  expect(res.headers()['retry-after']).toBe('600')
  await expect(page.getByRole('heading', { name: 'Too many tries' })).toBeVisible()
  await shot(page, 'email-sign-in-too-many')
})

test('a deep link opened signed out comes back to its page after the emailed link, past a typo', async ({ page, request }) => {
  const dan = 'dan@e2e.test'
  await account(request, dan)

  await page.goto('/account')
  await expect(page.getByRole('heading', { name: 'Sign in to continue' })).toBeVisible()
  await shot(page, 'signed-out-deep-link')
  // A typo first: the server's sign-in page says so and keeps the page they were on for the next try
  await page.getByLabel('Or sign in with a link by email').fill('dan@e2e')
  await page.getByRole('button', { name: 'Email me a link' }).click()
  await expect(page.getByText("That doesn't look like an email address.")).toBeVisible()
  await page.getByLabel('Email', { exact: true }).fill(dan)
  await page.getByRole('button', { name: 'Email me a sign-in link' }).click()
  await expect(page.getByRole('heading', { name: 'Check your inbox' })).toBeVisible()

  await page.goto(linkTo(await emailTo(dan, 'Your Fleetlayer sign-in link'), '/auth/email/sign-in'))
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page).toHaveURL(/\/account$/)
  // The terms come first, on the same page
  await acceptTerms(page)
  await expect(page.getByRole('heading', { name: 'Account', exact: true })).toBeVisible()
})
