import { type Browser, type Page, expect } from '@playwright/test'

/** A page of its own, signed in as `email` with the development sign-in (made if new). */
export async function signedIn(browser: Browser, email: string): Promise<Page> {
  const page = await (await browser.newContext()).newPage()
  const res = await page.request.post('/auth/dev-login', { data: { email } })
  expect(res.ok(), `dev-login as ${email} answered ${res.status()}`).toBeTruthy()
  return page
}
