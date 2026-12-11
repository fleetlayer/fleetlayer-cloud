// Organizations and invitations (app/src/auth/orgs.rs, invitations.rs, beta.rs; the members table and the invitations
// banner): staff inviting the owner into the beta from the waitlist, making an organization, inviting someone without
// an account who signs in by the emailed link, accepts and is told, withdrawing, an expired invitation sent again, the
// daily limit, an invitation withdrawn while its invitee has it open, declining, staff revoking, changing a role,
// removing a member; and the refusals: a taken or reserved slug, an invitee that's neither an address nor a login, a
// member who isn't an admin, the last admin. Sign-ups are closed
// (FLEETLAYER_WAITLIST=true): an organization's invitation lets a new person in only when its sender came in by a
// staff beta invitation, as the owner does here (sc-10757).
import { type Page, expect, test } from '@playwright/test'
import { emailTo, emailsTo, linkTo } from './mail'
import { acceptTerms, expireInvitations } from './seed'
import { signedIn } from './session'
import { shot, shotEveryLook } from './shots'
import { checkA11y } from './a11y'
import { pick } from './select'

const owner = 'olive@e2e.test'
const org = { name: 'Northwind Labs', slug: 'northwind-labs' }

/** The owner's organization page, with its members. */
async function members(page: Page) {
  await page.goto(`/${org.slug}`)
  await expect(page.getByRole('heading', { name: org.name, level: 1 })).toBeVisible()
}

async function invite(page: Page, invitee: string, role = 'Member') {
  await page.getByLabel('Email address or GitHub login').fill(invitee)
  await pick(page, 'Role', role)
  await page.getByRole('button', { name: 'Invite', exact: true }).click()
}

/** Headers for a raw API call as the app's own page makes it: JSON, and same-origin, which the request-forgery check
 * wants (without it the answer is a 419, never the check being tested). */
const api = { headers: { accept: 'application/json', 'sec-fetch-site': 'same-origin' } }

/** The members table's row naming `text`. */
const row = (page: Page, text: string) => page.getByRole('row').filter({ hasText: text })

test.describe.configure({ mode: 'serial' })

test('staff invite someone from the waitlist into the beta, and they join by the emailed links', async ({ browser }) => {
  // Sign-ups are closed: Olive joins the waitlist and confirms her address
  const page = await (await browser.newContext()).newPage()
  await page.goto('/')
  await page.getByLabel(/email/i).fill(owner)
  await page.getByRole('button', { name: 'Join the waitlist' }).click()
  await expect(page.getByRole('heading', { name: 'Check your inbox' })).toBeVisible()
  // The address a confirmation went to, so a typo shows
  await expect(page.getByText(`We've sent a link to confirm ${owner}.`)).toBeVisible()
  await page.goto(linkTo(await emailTo(owner, 'Confirm your place on the Fleetlayer waitlist'), '/waitlist/confirm'))
  await page.getByRole('button', { name: 'Confirm' }).click()
  await expect(page.getByRole('heading', { name: "You're on the waitlist" })).toBeVisible()
  await shotEveryLook(page, 'waitlist-confirmed')

  // Staff invite her into the beta from the waitlist page
  const staff = await signedIn(browser, 'staff@e2e.test')
  await staff.goto('/staff/waitlist')
  const entry = staff.getByRole('row').filter({ hasText: owner })
  await entry.getByRole('button', { name: 'Invite', exact: true }).click()
  await expect(entry.getByRole('button', { name: 'Resend' })).toBeVisible()

  // The invitation's link, then a sign-in link to the address it names, make her account
  const invitation = await emailTo(owner, "You're invited to hosted Fleetlayer")
  await page.goto(linkTo(invitation, '/join'))
  await expect(page.getByRole('heading', { name: "You're invited" })).toBeVisible()
  await expect(page.getByText('No invitation?')).toHaveCount(0)
  await expect(page.getByLabel('Email', { exact: true })).toHaveValue(owner)
  await shot(page, 'beta-join')
  await page.getByRole('button', { name: 'Email me a sign-in link' }).click()
  await page.goto(linkTo(await emailTo(owner, 'Your Fleetlayer sign-in link'), '/auth/email/sign-in'))
  await page.getByRole('button', { name: 'Sign in' }).click()
  await acceptTerms(page)
  await expect(page).toHaveURL(/\/olive$/)

  // Used once, the invitation's link is gone
  const again = await (await browser.newContext()).newPage()
  await again.goto(linkTo(invitation, '/join'))
  await expect(again.getByRole('heading', { name: "This invitation doesn't work any more" })).toBeVisible()
})

test('the owner makes an organization; a taken, reserved or malformed slug is refused', async ({ browser }) => {
  const page = await signedIn(browser, owner)
  await page.goto('/?all=1')
  await page.getByRole('button', { name: 'New organization' }).click()
  await page.getByLabel('Name').fill(org.name)
  await expect(page.getByLabel('Slug')).toHaveValue(org.slug)
  await shot(page, 'org-new')
  await page.getByRole('button', { name: 'Create organization' }).click()
  await expect(page).toHaveURL(new RegExp(`/${org.slug}$`))
  await expect(page.getByRole('heading', { name: org.name, level: 1 })).toBeVisible()
  await expect(row(page, 'olive')).toContainText('Only admin')

  await page.goto('/?all=1')
  await page.getByRole('button', { name: 'New organization' }).click()
  await page.getByLabel('Name').fill(org.name)
  await page.getByRole('button', { name: 'Create organization' }).click()
  await expect(page.getByRole('alert')).toHaveText('that slug is taken')
  await shot(page, 'org-new-taken')

  await page.getByLabel('Slug').fill('account')
  await page.getByRole('button', { name: 'Create organization' }).click()
  await expect(page.getByRole('alert')).toContainText("can't be a reserved word")

  await page.getByLabel('Slug').fill('Not A Slug')
  await expect(page.getByText('Use lowercase letters, digits and dashes.')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Create organization' })).toBeDisabled()
})

test('someone without an account is invited, signs in by the emailed link, and accepts', async ({ browser }) => {
  const pat = 'pat@e2e.test'
  const page = await signedIn(browser, owner)
  await members(page)

  await invite(page, 'not an address!')
  await expect(page.getByText(`"not an address!" isn't an email address or GitHub login`)).toBeVisible()

  await invite(page, pat)
  await expect(page.getByText(`Invited ${pat}. They join when they next sign in.`)).toBeVisible()
  await expect(row(page, pat)).toContainText('Member')
  await shot(page, 'org-invited')

  const email = await emailTo(pat, `olive invited you to ${org.name} on Fleetlayer`)
  expect(email.text).toContain(`invited you to join ${org.name} on Fleetlayer as a member`)
  expect(email.text).toContain('within 7 days')

  // Sign-ups are closed: the invitation is what gets Pat a link, and an account
  const invitee = await (await browser.newContext()).newPage()
  await invitee.goto('/login')
  await invitee.getByLabel('Email', { exact: true }).fill(pat)
  await invitee.getByRole('button', { name: 'Email me a sign-in link' }).click()
  await invitee.goto(linkTo(await emailTo(pat, 'Your Fleetlayer sign-in link'), '/auth/email/sign-in'))
  await invitee.getByRole('button', { name: 'Sign in' }).click()
  await acceptTerms(invitee)

  const banner = invitee.getByRole('region', { name: 'Invitations' })
  await expect(banner).toContainText(`olive invited you to join ${org.name} as a member.`)
  await shot(invitee, 'invitation-banner')
  await banner.getByRole('button', { name: 'Accept' }).click()
  await expect(invitee).toHaveURL(new RegExp(`/${org.slug}$`))
  await expect(invitee.getByRole('heading', { name: org.name, level: 1 })).toBeVisible()
  await expect(banner).toBeHidden()
  const joined = await emailTo(pat, `You joined ${org.name} on Fleetlayer`)
  expect(joined.text).toContain(`You're now a member of ${org.name} on Fleetlayer.`)
  expect(linkTo(joined, `/${org.slug}`)).toBe(`/${org.slug}`)
  // A member sees the members, and can't invite or manage them
  await expect(invitee.getByLabel('Email address or GitHub login')).toBeHidden()
  await expect(invitee.getByRole('button', { name: 'Remove' })).toHaveCount(0)
  await shot(invitee, 'org-as-member')
  const refused = await invitee.request.post(`/api/ui/orgs/${org.slug}/invitations`, {
    data: { invitee: 'someone@e2e.test', role: 'member' },
    ...api,
  })
  expect(refused.status()).toBe(403)

  await members(page)
  await expect(page.getByRole('combobox', { name: 'Role for pat' })).toHaveText('Member')
  await expect(row(page, 'pat')).not.toContainText('Expires')
})

test('an invitation is withdrawn, sent again once expired, and refused past the daily limit', async ({ browser }) => {
  const quinn = 'quinn@e2e.test'
  const page = await signedIn(browser, owner)
  await members(page)
  await invite(page, quinn, 'Read')
  expect((await emailTo(quinn, 'invited you')).text).toContain('as a read-only member')

  await row(page, quinn).getByRole('button', { name: 'Withdraw' }).click()
  await expect(row(page, quinn)).toHaveCount(0)

  // A week later, unanswered: it shows as expired, and sending it again gives it a fresh week
  await invite(page, quinn, 'Read')
  await emailTo(quinn, 'invited you', 2)
  await expireInvitations(quinn)
  await page.reload()
  await expect(row(page, quinn)).toContainText('Expired')
  await shot(page, 'org-invitation-expired')
  await row(page, quinn).getByRole('button', { name: 'Send again' }).click()
  await expect(row(page, quinn)).not.toContainText('Expired')
  await emailTo(quinn, 'invited you', 3)

  // Three a day is one address's limit, from every organization: a fourth is refused, and none goes
  await row(page, quinn).getByRole('button', { name: 'Resend' }).click()
  await expect(page.getByText('that person has been invited too often in the last 24 hours')).toBeVisible()
  await shot(page, 'org-invitation-limit')
  expect(await emailsTo(quinn, 'invited you')).toHaveLength(3)
})

test('an invitation withdrawn while its invitee has it open says so when they answer', async ({ browser }) => {
  const sol = 'sol@e2e.test'
  const invitee = await signedIn(browser, sol)
  const page = await signedIn(browser, owner)
  await members(page)
  await invite(page, sol)
  await emailTo(sol, 'invited you')

  await invitee.goto('/')
  const banner = invitee.getByRole('region', { name: 'Invitations' })
  await expect(banner).toContainText(`invited you to join ${org.name} as a member.`)
  await row(page, sol).getByRole('button', { name: 'Withdraw' }).click()
  await expect(row(page, sol)).toHaveCount(0)

  await banner.getByRole('button', { name: 'Accept' }).click()
  await expect(banner).toContainText('That invitation was withdrawn, or it expired.')
  await expect(banner.getByRole('button', { name: 'Accept' })).toHaveCount(0)
  await shot(invitee, 'invitation-gone')
  await expect(invitee).not.toHaveURL(new RegExp(`/${org.slug}$`))
  // Once it has expired, it isn't offered at all
  await invite(page, sol)
  await emailTo(sol, 'invited you', 2)
  await expireInvitations(sol)
  await invitee.reload()
  await expect(invitee.getByRole('heading', { level: 1 })).toBeVisible()
  await expect(banner).toBeHidden()
})

test('someone with an account declines', async ({ browser }) => {
  const rae = 'rae@e2e.test'
  const invitee = await signedIn(browser, rae)
  const page = await signedIn(browser, owner)
  await members(page)
  await invite(page, rae, 'Admin')
  await emailTo(rae, 'invited you')

  await invitee.goto('/')
  const banner = invitee.getByRole('region', { name: 'Invitations' })
  await expect(banner).toContainText(`invited you to join ${org.name} as an admin.`)
  await banner.getByRole('button', { name: 'Decline' }).click()
  await expect(banner).toBeHidden()

  await page.reload()
  await expect(row(page, rae)).toHaveCount(0)
})

test('staff revoke an open invitation', async ({ browser }) => {
  const sam = 'sam@e2e.test'
  const page = await signedIn(browser, owner)
  await members(page)
  await invite(page, sam)
  await expect(row(page, sam)).toHaveCount(1)

  const staff = await signedIn(browser, 'staff@e2e.test')
  await staff.goto('/staff')
  const open = staff.getByRole('row').filter({ hasText: sam })
  await expect(open).toContainText(org.name)
  await open.getByRole('button', { name: 'Revoke' }).click()
  await expect(open).toHaveCount(0)

  await page.reload()
  await expect(row(page, sam)).toHaveCount(0)
})

test('an admin changes a role and removes a member, who is told; the last admin stays', async ({ browser }) => {
  const page = await signedIn(browser, owner)
  await members(page)
  await expect(row(page, 'olive')).toContainText('Only admin')

  // The role list open, with what each role can do. shot() would scroll and move the focus, which closes it, so the
  // list is checked and shot as it is. It's modal: Radix hides the page from screen readers and keeps the focus in the
  // list, so the page's buttons, hidden but not disabled, can't be reached; axe's aria-hidden-focus still counts them.
  await page.getByRole('combobox', { name: 'Role for pat' }).click()
  await checkA11y(page, 'org-role-list', ['aria-hidden-focus'])
  await page.getByRole('listbox').screenshot({ path: '../tmp/e2e/screenshots/org-role-list.png', animations: 'disabled' })
  await page.getByRole('option', { name: /^Read\b/ }).click()
  await expect(page.getByRole('combobox', { name: 'Role for pat' })).toHaveText('Read')
  await page.reload()
  await expect(page.getByRole('combobox', { name: 'Role for pat' })).toHaveText('Read')
  await shot(page, 'org-members')

  await row(page, 'pat').getByRole('button', { name: 'Remove' }).click()
  await row(page, 'pat').getByRole('button', { name: 'Keep' }).click()
  await expect(row(page, 'pat')).toHaveCount(1)
  await row(page, 'pat').getByRole('button', { name: 'Remove' }).click()
  await row(page, 'pat').getByRole('button', { name: 'Remove' }).click()
  await expect(row(page, 'pat')).toHaveCount(0)
  await emailTo('pat@e2e.test', `You were removed from ${org.name}`)

  // The last admin can't be demoted through the API either
  const shown = await (await page.request.get(`/api/ui/orgs/${org.slug}/members`, api)).json()
  const olive = shown.members.find((m: { email: string }) => m.email === owner)
  const res = await page.request.patch(`/api/ui/orgs/${org.slug}/members/${olive.id}`, {
    data: { role: 'member' },
    ...api,
  })
  expect(res.status()).toBe(422)
  expect(await res.text()).toContain('the organization needs another admin first')
})
