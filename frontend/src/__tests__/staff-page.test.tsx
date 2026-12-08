import { afterEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { renderLive, serve } from './live'

vi.mock('@tanstack/react-router', () => import('./router-stub'))

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

const { StaffPage } = await import('../pages/StaffPage')

const signup = {
  name: 'Ada',
  email: 'ada@example.com',
  login: 'ada',
  created_at: '2026-12-01T09:00:00Z',
  heard_about: 'GitHub',
}
const invitation = {
  id: 'inv1',
  invitee: 'grace@example.com',
  role: 'member',
  organization: { slug: 'acme', name: 'Acme' },
  invited_by: 'Ada',
  sends: 2,
  created_at: '2026-12-01T09:00:00Z',
  expires_at: '2026-12-08T09:00:00Z',
}
const plane = (id: string, releasable: boolean) => ({
  id,
  name: id,
  address: `${id}.fleetlayer.cloud`,
  state: releasable ? 'requested' : 'ready',
  releasable,
  sent: !releasable,
  deleted_at: null,
  organization: { slug: 'acme', name: 'Acme' },
  created_by: null,
  created_at: '2026-12-01T09:00:00Z',
})

describe('the staff page', () => {
  it('lists sign-ups, open invitations to revoke, and plane names to release once confirmed', async () => {
    const sent = serve({
      'GET /api/ui/staff/signups': {
        signups: [signup, { ...signup, email: 'x@example.com', login: null, heard_about: null }],
      },
      'GET /api/ui/staff/invitations': { invitations: [invitation] },
      'DELETE /api/ui/staff/invitations/inv1': [204, undefined],
      'GET /api/ui/staff/planes': { planes: [plane('squat', true), plane('live', false)], support_windows: true },
      'DELETE /api/ui/staff/planes/squat': [409, { description: 'It has been sent to the provisioner.' }],
    })
    renderLive(<StaffPage />)
    expect(await screen.findByText('@ada')).toBeTruthy()
    expect(screen.getByText('x@example.com')).toBeTruthy()
    expect(screen.getByRole('link', { name: 'Waitlist' }).getAttribute('href')).toBe('/staff/waitlist')

    const invite = (await screen.findByText('grace@example.com')).closest('tr')!
    expect(invite.textContent).toContain('sent 2 times')
    fireEvent.click(within(invite).getByRole('button', { name: 'Revoke' }))
    await waitFor(() => expect(sent.some((s) => s.method === 'DELETE' && s.path.endsWith('/inv1'))).toBe(true))

    const squat = (await screen.findByText('squat.fleetlayer.cloud')).closest('tr')!
    const live = screen.getByText('live.fleetlayer.cloud').closest('tr')!
    expect(within(live).queryByRole('button')).toBeNull()
    expect(within(live).getByRole('link', { name: 'Support' }).getAttribute('href')).toBe('/staff/planes/live/support')
    expect(within(squat).queryByRole('link', { name: 'Support' })).toBeNull()
    const confirm = vi.spyOn(window, 'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true)
    fireEvent.click(within(squat).getByRole('button', { name: 'Release' }))
    expect(sent.some((s) => s.path.endsWith('/planes/squat'))).toBe(false)
    fireEvent.click(within(squat).getByRole('button', { name: 'Release' }))
    expect(confirm).toHaveBeenLastCalledWith(
      'Release squat.fleetlayer.cloud? Acme loses the name and anyone can take it.',
    )
    expect(await screen.findByText('It has been sent to the provisioner.')).toBeTruthy()
  })

  it('says when there is nothing yet, and leaves plane names out while onboarding is off', async () => {
    serve({
      'GET /api/ui/staff/signups': { signups: [] },
      'GET /api/ui/staff/invitations': { invitations: [] },
      'GET /api/ui/staff/planes': [404, { error: 'not_found' }],
    })
    renderLive(<StaffPage />)
    expect(await screen.findByText('No sign-ups yet')).toBeTruthy()
    expect(await screen.findByText('No open invitations')).toBeTruthy()
    await waitFor(() => expect(vi.mocked(fetch)).toHaveBeenCalledTimes(3))
    await waitFor(() => expect(screen.queryByText('Plane names')).toBeNull())
  })

  it('shows why the sign-ups could not be loaded', async () => {
    serve({ 'GET /api/ui/staff/signups': [403, { description: 'Staff only.' }] })
    renderLive(<StaffPage />)
    expect(await screen.findByText('Staff only.')).toBeTruthy()
  })
})
