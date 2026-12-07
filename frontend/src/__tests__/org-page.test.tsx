import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { cleanup, screen } from '@testing-library/react'
import { me, renderLive, serve } from './live'
import { route } from './router-stub'
import type { Org, Planes } from '../api/types'

vi.mock('@tanstack/react-router', () => import('./router-stub'))

beforeEach(() => {
  route.params = { org: 'acme' }
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

const { OrgPage } = await import('../pages/OrgPage')

const ada = {
  id: 'u1',
  name: 'Ada',
  email: 'ada@example.com',
  avatar_url: null,
  login: null,
  identities: [],
  role: 'admin' as const,
  source: 'created' as const,
  since: '2026-12-01T09:00:00Z',
  billing_owner: true,
  you: true,
}
const org = (over: Partial<Org> = {}): Org => ({
  ...me().organizations[0],
  billing_email: null,
  members: [ada],
  invitations: [],
  delete_blocked: null,
  ...over,
})
const planes = (over: Partial<Planes> = {}): Planes => ({
  planes: [],
  can_create: true,
  self_hosted: false,
  hosted_open: false,
  domain: 'fleetlayer.cloud',
  regions: [{ key: 'eu', label: 'EU (Germany)' }],
  ...over,
})

describe('the organization page', () => {
  it('shows the plan, offers to set up a control plane, and lists the members', async () => {
    serve({ 'GET /api/ui/orgs/acme': org(), 'GET /api/ui/orgs/acme/planes': planes(), 'GET /api/ui/me': me() })
    renderLive(<OrgPage />)
    expect(await screen.findByRole('heading', { name: 'Acme', level: 1 })).toBeTruthy()
    expect(screen.getByTitle('Plan and billing').getAttribute('href')).toBe('/acme/billing')
    expect((await screen.findByRole('link', { name: 'Get started' })).getAttribute('href')).toBe('/acme/start')
    expect(screen.getByText('ada@example.com')).toBeTruthy()
    expect(screen.getByRole('heading', { name: 'Delete Acme' })).toBeTruthy()
  })

  it('says an organization runs its own plane, with a way to change it', async () => {
    serve({
      'GET /api/ui/orgs/acme': org(),
      'GET /api/ui/orgs/acme/planes': planes({ self_hosted: true }),
      'GET /api/ui/me': me(),
    })
    renderLive(<OrgPage />)
    expect(await screen.findByText(/control plane: self-hosted/)).toBeTruthy()
    expect(screen.getByRole('link', { name: 'change' }).getAttribute('href')).toBe('/acme/start')
    expect(screen.queryByRole('link', { name: 'Get started' })).toBeNull()
  })

  it('shows its plane’s card, and nothing about planes while onboarding is off', async () => {
    const plane = {
      id: 'p1',
      name: 'acme',
      address: 'acme.fleetlayer.cloud',
      region: 'eu',
      state: 'requested' as const,
      created_at: '2026-12-01T09:00:00Z',
      hooks_url: null,
      dashboard_url: null,
      problem: null,
      setup: { plane_id: null, waiting_for_owner: false, has_root: false },
      lapse: null,
    }
    serve({
      'GET /api/ui/orgs/acme': org(),
      'GET /api/ui/orgs/acme/planes': planes({ planes: [plane] }),
      'GET /api/ui/me': me(),
    })
    renderLive(<OrgPage />)
    expect(await screen.findByText('acme.fleetlayer.cloud')).toBeTruthy()
    cleanup()

    serve({
      'GET /api/ui/orgs/acme': org({ role: 'member' }),
      'GET /api/ui/orgs/acme/planes': [404, { error: 'not_found' }],
      'GET /api/ui/me': me(),
    })
    renderLive(<OrgPage />)
    expect(await screen.findByRole('heading', { name: 'Acme', level: 1 })).toBeTruthy()
    expect(screen.queryByText('Set up your control plane')).toBeNull()
    expect(screen.queryByRole('heading', { name: 'Delete Acme' })).toBeNull()
  })

  it('reads an unknown organization as not found', async () => {
    serve({ 'GET /api/ui/orgs/acme': [404, { error: 'not_found' }], 'GET /api/ui/me': me() })
    renderLive(<OrgPage />)
    expect(await screen.findByText('Not found')).toBeTruthy()
  })
})
