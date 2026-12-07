import { expect } from '@playwright/test'

/** An email the app sent, as the fake Postmark kept it (e2e/fakes/server.mjs). */
export interface Email {
  from: string
  to: string
  replyTo: string | null
  subject: string
  text: string
  html: string
}

const fakes = process.env.E2E_FAKES_URL ?? 'http://127.0.0.1:5161'

/** Every email sent so far, oldest first. */
export async function emails(): Promise<Email[]> {
  const res = await fetch(`${fakes}/_fake/emails`)
  if (!res.ok) throw new Error(`the fake Postmark answered ${res.status}: is scripts/ci/e2e running it?`)
  return (await res.json()) as Email[]
}

/** Emails to `to`, oldest first; with `subject`, only those whose subject contains it. */
export async function emailsTo(to: string, subject?: string): Promise<Email[]> {
  return (await emails()).filter((e) => e.to === to && (!subject || e.subject.includes(subject)))
}

/** The newest email to `to` (whose subject contains `subject`), waiting for the worker to send it. `count` is how
 * many such emails there must be by then, so a test waiting for a second one never reads the first. */
export async function emailTo(to: string, subject: string, count = 1): Promise<Email> {
  await expect
    .poll(async () => (await emailsTo(to, subject)).length, {
      message: `email ${count} to ${to} with "${subject}" in its subject`,
      timeout: 20_000,
    })
    .toBeGreaterThanOrEqual(count)
  const found = await emailsTo(to, subject)
  return found[found.length - 1]
}

/** The link in an email's text that goes to `path` on the app, as a path and query (the tests' base URL is the app). */
export function linkTo(email: Email, path: string): string {
  const url = email.text.split(/\s+/).find((word) => word.startsWith('http') && new URL(word).pathname === path)
  if (!url) throw new Error(`no link to ${path} in the email "${email.subject}":\n${email.text}`)
  const parsed = new URL(url)
  return parsed.pathname + parsed.search
}
