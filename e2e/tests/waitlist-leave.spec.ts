// The waitlist's emailed links (app/src/waitlist.rs): an address joins, confirms by the link, and leaves by the other
// one, which deletes the row and the emails sent to it. A link that no longer works says so, with a way back.
import { expect, test } from '@playwright/test'
import { emailTo, linkTo } from './mail'
import { sql } from './seed'
import { shot } from './shots'

const address = 'leaver@e2e.test'
const subject = 'Confirm your place on the Fleetlayer waitlist'

test('an address confirms by its emailed link, then leaves by the other, and nothing of it is kept', async ({ page }) => {
  await page.goto('/')
  await page.getByLabel(/email/i).fill(address)
  await page.getByRole('button', { name: 'Join the waitlist' }).click()
  await expect(page.getByRole('heading', { name: 'Check your inbox' })).toBeVisible()

  const email = await emailTo(address, subject)
  await page.goto(linkTo(email, '/waitlist/confirm'))
  await expect(page.getByText(`Confirm ${address} for the hosted Fleetlayer waitlist.`)).toBeVisible()
  await page.getByRole('button', { name: 'Confirm' }).click()
  await expect(page.getByRole('heading', { name: "You're on the waitlist" })).toBeVisible()
  // The same link again says it's done, rather than asking twice
  await page.goto(linkTo(email, '/waitlist/confirm'))
  await expect(page.getByRole('heading', { name: "You're on the waitlist" })).toBeVisible()

  const leave = linkTo(email, '/waitlist/leave')
  await page.goto(leave)
  await expect(page.getByText(`This takes ${address} off the hosted Fleetlayer waitlist`)).toBeVisible()
  await shot(page, 'waitlist-leave')
  await page.getByRole('button', { name: 'Leave the waitlist' }).click()
  await expect(page.getByRole('heading', { name: "You've left the waitlist" })).toBeVisible()

  const kept = await sql<{ n: number }>(
    "SELECT (SELECT count(*) FROM waitlist WHERE lower(email) = $1) + (SELECT count(*) FROM emails WHERE kind LIKE 'waitlist%' AND lower(recipient) = $1) AS n",
    [address],
  )
  expect(Number(kept[0].n)).toBe(0)

  const again = await page.goto(leave)
  expect(again?.status()).toBe(404)
  await expect(page.getByRole('heading', { name: "This link doesn't work any more" })).toBeVisible()
  await expect(page.getByRole('link', { name: 'join again' })).toHaveAttribute('href', '/')
})
