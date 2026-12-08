// Pages against the real hooks and client (src/api), with `fetch` answered from a table of routes instead of the
// server: what each request sent is kept, so a test checks the method, path and body as well as what the page shows.
import type { ReactNode } from 'react'
import { render } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { vi } from 'vitest'
import type { Me } from '../api/types'

/** A route's answer: a JSON body (200), or `[status, body]`; a function gets the request's JSON body. */
type Answer = unknown | [number, unknown]
export type Routes = Record<string, Answer | ((body: unknown) => Answer)>

export type Sent = { method: string; path: string; body: unknown }

/** Answers `fetch` from `routes`, keyed `'GET /api/ui/me'`; anything else is a 404. Returns what was sent. */
export function serve(routes: Routes): Sent[] {
  const sent: Sent[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn(async (path: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET'
      const body = typeof init.body === 'string' ? JSON.parse(init.body) : undefined
      sent.push({ method, path, body })
      const route = routes[`${method} ${path}`]
      if (route === undefined) return json(404, { error: 'not_found', description: `no route for ${method} ${path}` })
      const answer = typeof route === 'function' ? route(body) : route
      return Array.isArray(answer) && typeof answer[0] === 'number' && answer.length === 2
        ? json(answer[0], answer[1])
        : json(200, answer)
    }),
  )
  return sent
}

function json(status: number, body: unknown): Response {
  // A 204 may carry no body at all, not even an empty one
  return new Response(body === undefined ? null : JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  })
}

/** Render inside a query client that fetches (no retries), as the app does. `known`: queries already loaded, as the
 * app's shell has `me` before a page that reads `useMe().data!`. */
export function renderLive(ui: ReactNode, known: [readonly unknown[], unknown][] = []) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  for (const [key, data] of known) client.setQueryData(key, data)
  return { client, ...render(<QueryClientProvider client={client}>{ui}</QueryClientProvider>) }
}

/** A signed-in person with one organization in its trial, for `GET /api/ui/me`. */
export function me(over: Partial<Me> = {}): Me {
  return {
    user: { name: 'Ada', email: 'ada@example.com', login: null, identities: [], avatar_url: null },
    forges: ['github'],
    organizations: [
      {
        slug: 'acme',
        name: 'Acme',
        role: 'admin',
        billing: {
          plan: null,
          standing: 'trial',
          trial_ends_at: new Date(Date.now() + 5 * 86400_000).toISOString(),
          renews_at: null,
          cancel_at_period_end: false,
          trialing: false,
          billing_problem: null,
          people: 1,
          seats: null,
          storage: { included_gb: 10, per_person_gb: 10, packs: 0, pack_gb: 50, total_gb: 10 },
          monthly_cap_cents: null,
        },
      },
    ],
    notifications: { receipts: true },
    ...over,
  }
}
