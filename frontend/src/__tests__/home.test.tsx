import { afterEach, describe, expect, it, vi } from 'vitest'
import { cleanup, render } from '@testing-library/react'

// `/` signed out: the server answers it with its waitlist page, so the app only sees it when a session ended while the
// page was open. It reloads `/` for the server's page and never renders anything of its own.
const hosts = vi.hoisted(() => ({ left: [] as string[] }))
vi.mock('../lib/hosts', () => ({ leaveFor: (url: string) => hosts.left.push(url) }))
vi.mock('@tanstack/react-router', () => ({
  Navigate: () => null,
  getRouteApi: () => ({ useSearch: () => ({}) }),
}))
vi.mock('../api/hooks', () => ({ useMe: () => ({ isPending: false, data: null }) }))
vi.mock('../components/AppShell', () => ({ AppShell: () => <main data-testid="app" /> }))
vi.mock('../pages/OrgsPage', () => ({ OrgsPage: () => null }))

const { Home } = await import('../pages/Home')

describe('the front page, signed out', () => {
  afterEach(cleanup)
  it('reloads / for the server’s waitlist page', () => {
    hosts.left = []
    const { queryByTestId } = render(<Home />)
    expect(queryByTestId('app')).toBeNull()
    expect(hosts.left).toEqual(['/'])
  })
})
