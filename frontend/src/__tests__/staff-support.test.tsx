import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { renderLive, serve, type Sent } from './live'
import { route } from './router-stub'
import type { SupportWindow } from '../api/support'

vi.mock('@tanstack/react-router', () => import('./router-stub'))

beforeEach(() => {
  route.params = { id: 'p1' }
})

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

const { StaffSupportPage } = await import('../pages/StaffSupportPage')

const base = '/api/ui/staff/planes/p1/support-windows'
const last = (xs: Sent[]): Sent | undefined => xs[xs.length - 1]
const plane = {
  id: 'p1',
  name: 'acme',
  address: 'acme.fleetlayer.cloud',
  plane_id: 'fp_abcdefghijklmnopqrstuvwxyz',
  organization: { slug: 'acme', name: 'Acme' },
}
const win = (over: Partial<SupportWindow> = {}): SupportWindow => ({
  id: 'sw_1',
  state: 'closed',
  decides: null,
  staff: 'sam-pid',
  staff_name: 'Sam Lee',
  agent: false,
  key_fingerprint: 'SHA256:6a38 03d5',
  ticket: 'sc-1234',
  reason: 'Their node won’t link.',
  minutes: 30,
  asked_at: '2026-12-08T09:00:00Z',
  decided_at: '2026-12-08T09:02:00Z',
  opened_at: '2026-12-08T09:02:00Z',
  ends_at: '2026-12-08T09:32:00Z',
  closed_at: '2026-12-08T09:10:00Z',
  closed_by: 'owner',
  ...over,
})

describe('a plane’s support windows', () => {
  it('relays a pasted ask and shows who decides it', async () => {
    const waiting = win({ id: 'sw_2', state: 'waiting', decides: 'an owner of the plane', closed_by: null })
    const sent = serve({
      [`GET ${base}`]: { plane, you: 'sam-pid', windows: [win()] },
      [`POST ${base}`]: (body: unknown) =>
        (body as { signed: string }).signed === 'bad'
          ? [422, { description: 'this certificate is another staff member’s: ask with your own' }]
          : { window: waiting },
    })
    renderLive(<StaffSupportPage />)
    expect(await screen.findByText('Sam Lee')).toBeTruthy()
    expect(screen.getByText(/fleetlayer support ask --cell acme --plane fp_abcdefghijklmnopqrstuvwxyz/)).toBeTruthy()
    expect(screen.getByText('closed').closest('.pill')?.getAttribute('title')).toBe('Closed by the owner')

    const paste = screen.getByLabelText('What it printed')
    const submit = screen.getByRole('button', { name: 'Ask the owner' })
    expect(submit.hasAttribute('disabled')).toBe(true)
    fireEvent.change(paste, { target: { value: 'bad' } })
    fireEvent.click(submit)
    expect(await screen.findByText('this certificate is another staff member’s: ask with your own')).toBeTruthy()

    fireEvent.change(paste, { target: { value: '{"certificate":{},"ask":{}}' } })
    fireEvent.click(submit)
    expect(await screen.findByText('Waiting: an owner of the plane decides.')).toBeTruthy()
    expect(last(sent.filter((s) => s.method === 'POST'))?.body).toEqual({ signed: '{"certificate":{},"ask":{}}' })
  })

  it('closes a live window signed or unsigned, and follows it', async () => {
    const open = win({ id: 'sw_3', state: 'open', closed_at: null, closed_by: null })
    const sent = serve({
      [`GET ${base}`]: { plane, you: 'sam-pid', windows: [open] },
      [`GET ${base}/sw_3`]: { window: open },
      [`POST ${base}/sw_3/close`]: { window: { ...open, state: 'closed', closed_by: 'staff' } },
    })
    renderLive(<StaffSupportPage />)
    const row = (await screen.findByText('Sam Lee')).closest('tr')!
    expect(row.textContent).toContain('until')
    fireEvent.click(within(row).getByRole('button', { name: 'Close…' }))
    expect(
      screen.getByText(/fleetlayer support close --plane fp_abcdefghijklmnopqrstuvwxyz --window sw_3/),
    ).toBeTruthy()

    fireEvent.change(screen.getByLabelText('What the close printed'), { target: { value: '{"close":{}}' } })
    fireEvent.click(screen.getByRole('button', { name: 'Close it' }))
    await waitFor(() =>
      expect(sent.find((s) => s.path === `${base}/sw_3/close`)?.body).toEqual({ signed: '{"close":{}}' }),
    )

    fireEvent.click(await within(row).findByRole('button', { name: 'Close…' }))
    const confirm = vi.spyOn(window, 'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true)
    fireEvent.click(screen.getByRole('button', { name: 'Close unsigned' }))
    expect(sent.filter((s) => s.path.endsWith('/close'))).toHaveLength(1)
    fireEvent.click(screen.getByRole('button', { name: 'Close unsigned' }))
    expect(confirm).toHaveBeenCalledTimes(2)
    await waitFor(() => expect(last(sent.filter((s) => s.path.endsWith('/close')))?.body).toEqual({ signed: null }))
  })

  it('says when the plane has nothing to read yet, or no windows', async () => {
    serve({ [`GET ${base}`]: { plane: { ...plane, plane_id: null }, you: 'sam-pid', windows: [] } })
    renderLive(<StaffSupportPage />)
    expect(await screen.findByText('The plane isn’t set up yet, so there’s nothing to read.')).toBeTruthy()
    expect(screen.getByText('No windows asked for on this plane')).toBeTruthy()
  })
})
