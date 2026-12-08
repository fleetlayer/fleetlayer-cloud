// The browser tab's title for each screen ("Billing · Acme · Fleetlayer"), set from the route in one place rather than
// in each page. Before this every screen was just "Fleetlayer" (the first-customer walk, sc-10784).
import { useEffect } from 'react'
import { useMatches } from '@tanstack/react-router'
import { useOrg } from '../api/hooks'

/** Each route's own title; an organization's screens add its name. */
const TITLES: Record<string, string> = {
  '/': 'Organizations',
  '/account': 'Account',
  '/account/ask': 'Ask for something',
  '/device': 'Sign in the CLI',
  '/staff': 'Sign-ups · Staff',
  '/staff/feedback': 'Feedback · Staff',
  '/staff/emails': 'Emails · Staff',
  '/staff/waitlist': 'Waitlist · Staff',
  '/$org/start': 'Get started',
  '/$org/billing': 'Billing',
  '/$org/billing/payment-methods': 'Payment methods · Billing',
  '/$org/billing/invoices': 'Invoices · Billing',
}

/** `parts` joined into the tab's title, ending in Fleetlayer. */
export function titleOf(...parts: (string | undefined)[]): string {
  return [...parts.filter(Boolean), 'Fleetlayer'].join(' · ')
}

function useTitle(title: string) {
  useEffect(() => {
    document.title = title
  }, [title])
}

function OrgTitle({ org, own }: { org: string; own?: string }) {
  const q = useOrg(org)
  useTitle(titleOf(own, q.data?.name ?? org))
  return null
}

function PlainTitle({ own }: { own?: string }) {
  useTitle(titleOf(own))
  return null
}

export function PageTitle() {
  const matches = useMatches()
  const leaf = matches[matches.length - 1]
  const own = leaf ? TITLES[leaf.fullPath.replace(/\/$/, '') || '/'] : undefined
  const org = (leaf?.params as { org?: string } | undefined)?.org
  return org ? <OrgTitle org={org} own={own} /> : <PlainTitle own={own} />
}
