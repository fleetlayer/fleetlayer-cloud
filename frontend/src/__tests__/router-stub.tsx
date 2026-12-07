// A stand-in for @tanstack/react-router in unit tests: `vi.mock('@tanstack/react-router', () => import('./router-stub'))`.
// Links render as plain anchors with their path filled in, navigation is recorded in `navigate`, and a page's params
// and search come from `route`.
import type { AnchorHTMLAttributes } from 'react'
import { vi } from 'vitest'

/** What the page reads as its params and search; tests set it before rendering. */
export const route: { params: Record<string, string>; search: Record<string, unknown> } = { params: {}, search: {} }

/** Every navigation the page asked for. */
export const navigate = vi.fn()

function fill(to: string, params: Record<string, string> = {}) {
  return to.replace(/\$(\w+)/g, (_, k: string) => params[k] ?? `$${k}`)
}

export function Link({
  to,
  params,
  search: _search,
  children,
  ...rest
}: {
  to: string
  params?: Record<string, string>
  search?: unknown
} & Omit<AnchorHTMLAttributes<HTMLAnchorElement>, 'href'>) {
  return (
    <a href={fill(to, params)} {...rest}>
      {children}
    </a>
  )
}

export const useNavigate = () => navigate
export const useParams = () => route.params
export const getRouteApi = () => ({ useParams: () => route.params, useSearch: () => route.search })
export const Navigate = ({ to }: { to: string }) => <span data-navigate={to} />
export const Outlet = () => null
