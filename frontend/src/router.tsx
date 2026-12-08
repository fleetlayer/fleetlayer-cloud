// From VisualCI (Apache-2.0), changed: no projects, builds, snapshots, pulls, repositories or OAuth consent; the staff
// waitlist.
import { Outlet, createRootRouteWithContext, createRoute, createRouter } from '@tanstack/react-router'
import { parseSearch, stringifySearch } from './lib/searchParams'
import type { QueryClient } from '@tanstack/react-query'
import { AppGate, NotFound } from './components/AppShell'
import { Home } from './pages/Home'
import { OrgPage } from './pages/OrgPage'
import { BillingPage } from './pages/BillingPage'
import { AccountPage } from './pages/AccountPage'
import { StaffFeedbackPage } from './pages/StaffFeedbackPage'
import { StaffEmailsPage } from './pages/StaffEmailsPage'
import { StaffPage } from './pages/StaffPage'
import { StaffWaitlistPage } from './pages/StaffWaitlistPage'
import { StaffSupportPage } from './pages/StaffSupportPage'
import { AskPage } from './pages/AskPage'
import { DevicePage } from './pages/DevicePage'
import { StartPage } from './pages/StartPage'
import { PageTitle } from './components/PageTitle'

const rootRoute = createRootRouteWithContext<{ queryClient: QueryClient }>()({
  component: () => (
    <>
      <PageTitle />
      <Outlet />
    </>
  ),
  notFoundComponent: NotFound,
})

const homeRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/',
  component: Home,
  // `?all=1` lists the organizations even when there's one (otherwise `/` goes straight to it).
  validateSearch: (search: Record<string, unknown>): { all?: boolean } => (search.all ? { all: true } : {}),
})

// Every signed-in screen below `/` sits in this pathless layout: the top bar, and a sign-in prompt for deep links
// opened while signed out.
const appRoute = createRoute({ getParentRoute: () => rootRoute, id: '_app', component: AppGate })

// `account` is a reserved organization slug, so this static route never hides an organization.
const accountRoute = createRoute({ getParentRoute: () => appRoute, path: 'account', component: AccountPage })

// `staff` is reserved too. The API answers 404 to anyone who isn't staff.
const staffFeedbackRoute = createRoute({
  getParentRoute: () => appRoute,
  path: 'staff/feedback',
  component: StaffFeedbackPage,
})
const staffEmailsRoute = createRoute({
  getParentRoute: () => appRoute,
  path: 'staff/emails',
  component: StaffEmailsPage,
})
const staffWaitlistRoute = createRoute({
  getParentRoute: () => appRoute,
  path: 'staff/waitlist',
  component: StaffWaitlistPage,
})
const staffRoute = createRoute({ getParentRoute: () => appRoute, path: 'staff', component: StaffPage })
const staffSupportRoute = createRoute({
  getParentRoute: () => appRoute,
  path: 'staff/planes/$id/support',
  component: StaffSupportPage,
})
const askRoute = createRoute({ getParentRoute: () => appRoute, path: 'account/ask', component: AskPage })
// `device` is a reserved slug: the CLI's sign-in sends people here to approve its code.
const deviceRoute = createRoute({ getParentRoute: () => appRoute, path: 'device', component: DevicePage })

const orgRoute = createRoute({ getParentRoute: () => appRoute, path: '$org', component: OrgPage })

// Getting started: where the organization's control plane runs (sc-9535). Not found while the server's onboarding is off.
const startRoute = createRoute({ getParentRoute: () => appRoute, path: '$org/start', component: StartPage })

const billingRoute = createRoute({
  getParentRoute: () => appRoute,
  path: '$org/billing',
  component: () => <BillingPage tab="plan" />,
})
const billingMethodsRoute = createRoute({
  getParentRoute: () => appRoute,
  path: '$org/billing/payment-methods',
  component: () => <BillingPage tab="payment-methods" />,
})
const billingInvoicesRoute = createRoute({
  getParentRoute: () => appRoute,
  path: '$org/billing/invoices',
  component: () => <BillingPage tab="invoices" />,
})

const routeTree = rootRoute.addChildren([
  homeRoute,
  appRoute.addChildren([
    accountRoute,
    askRoute,
    deviceRoute,
    staffRoute,
    staffFeedbackRoute,
    staffEmailsRoute,
    staffWaitlistRoute,
    staffSupportRoute,
    orgRoute,
    billingRoute,
    billingMethodsRoute,
    billingInvoicesRoute,
    startRoute,
  ]),
])

export function makeRouter(queryClient: QueryClient) {
  return createRouter({
    routeTree,
    context: { queryClient },
    scrollRestoration: true,
    defaultPreload: 'intent',
    defaultPreloadStaleTime: 0,
    parseSearch,
    stringifySearch,
  })
}

declare module '@tanstack/react-router' {
  interface Register {
    router: ReturnType<typeof makeRouter>
  }
}
