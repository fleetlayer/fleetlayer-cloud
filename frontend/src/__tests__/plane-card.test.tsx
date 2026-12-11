import { afterEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render } from '@testing-library/react'
import type { Plane, PlaneState } from '../api/types'

const mutate = vi.fn()
vi.mock('../api/hooks', () => ({
  useSetupCode: () => ({ mutate, isPending: false, error: null }),
}))

const { PlaneCard } = await import('../components/PlaneCard')

afterEach(() => {
  cleanup()
  mutate.mockReset()
})

const states: PlaneState[] = ['requested', 'creating', 'ready', 'failed', 'suspended']

function plane(
  state: PlaneState,
  setup: Partial<Plane['setup']> = {},
  hooks_url: string | null = null,
  dashboard_url: string | null = null,
): Plane {
  return {
    id: 'p1',
    name: 'acme',
    address: 'acme.fleetlayer.cloud',
    region: 'eu',
    state,
    created_at: '2026-12-05T00:00:00Z',
    hooks_url,
    dashboard_url,
    setup: { plane_id: null, waiting_for_owner: false, has_root: false, ...setup },
  }
}

describe('the plane card', () => {
  it('asks a plane on the built-in rules for its own, with the two commands, and no other plane (sc-11257)', () => {
    const made = { plane_id: 'fk_abc', has_root: true }
    const { container, getByRole } = render(<PlaneCard plane={plane('ready', made)} />)
    expect(getByRole('region', { name: 'Your rules' })).toBeTruthy()
    expect(container.textContent).toContain('Your plane uses the default rules')
    const text = container.textContent ?? ''
    expect(text).toContain('fleetlayer plane root key-log check --url https://acme.fleetlayer.cloud --no-witnesses')
    expect(text).toContain('fleetlayer plane root sign-policy --url https://acme.fleetlayer.cloud --policy policy.yaml')
    // Said plainly: the check has no witnesses, and nothing claims one's protection
    expect(text).toContain('without witnesses')
    expect(text).not.toMatch(/witnessed by|cosigned by/i)
    cleanup()
    // Its cell's published address, when there is one (sc-10918), with the path it may carry
    const published = { ...plane('ready', made), api_url: 'https://acme.eu.cells.example/p/' }
    const atUrl = render(<PlaneCard plane={published} />).container.textContent ?? ''
    expect(atUrl).toContain('key-log check --url https://acme.eu.cells.example/p --no-witnesses')
    expect(atUrl).toContain('sign-policy --url https://acme.eu.cells.example/p --policy policy.yaml')
    cleanup()
    const own = render(<PlaneCard plane={plane('ready', { ...made, own_policy: true })} />)
    expect(own.container.textContent).not.toContain('Your rules')
    cleanup()
    // Before its fleet key is made, or while it isn't running, there's nothing to sign with
    for (const p of [plane('ready', { waiting_for_owner: true }), plane('suspended', made), plane('creating')]) {
      const other = render(<PlaneCard plane={p} />)
      expect(other.container.textContent).not.toContain('Your rules')
      cleanup()
    }
  })

  it('shows every state the API sends', () => {
    for (const state of states) {
      const { container } = render(<PlaneCard plane={plane(state)} />)
      expect(container.textContent).toContain('acme.fleetlayer.cloud')
      cleanup()
    }
  })

  it('says a kept name is being started only where hosted planes start (sc-10922)', () => {
    const closed = render(<PlaneCard plane={plane('requested')} />)
    expect(closed.container.textContent).toContain('Hosted planes aren’t running yet.')
    cleanup()
    const open = render(<PlaneCard plane={plane('requested')} open />)
    expect(open.container.textContent).toContain('We’re starting it now. This page updates when it’s running.')
    expect(open.container.textContent).not.toContain('aren’t running yet')
  })

  it('shows a running plane its webhook address to copy, and only a running one', () => {
    const url = 'https://hooks-acme.fleetlayer.cloud'
    const { container, getByRole } = render(<PlaneCard plane={plane('ready', {}, url)} />)
    expect(container.textContent).toContain(url)
    expect(getByRole('heading', { name: 'Webhooks' })).toBeTruthy()
    cleanup()
    for (const state of states.filter((s) => s !== 'ready')) {
      const other = render(<PlaneCard plane={plane(state, {}, url)} />)
      expect(other.container.textContent).not.toContain(url)
      cleanup()
    }
    const none = render(<PlaneCard plane={plane('ready')} />)
    expect(none.container.textContent).not.toContain('Webhooks')
  })

  it('links a set-up running plane to its dashboard, where a browser is paired, and no other plane', () => {
    const url = 'https://dash-acme.fleetlayer.cloud'
    const done = { plane_id: 'fp_abc', has_root: true }
    const { getByRole } = render(<PlaneCard plane={plane('ready', done, null, url)} />)
    expect(getByRole('heading', { name: 'Dashboard' })).toBeTruthy()
    expect(getByRole('link', { name: url }).getAttribute('href')).toBe(url)
    const pair = getByRole('link', { name: 'Pair a browser' })
    expect(pair.getAttribute('href')).toBe(`${url}/_/browser`)
    expect(pair.getAttribute('rel')).toContain('noopener')
    cleanup()
    // Not set up yet (the app pairs browsers as plane root), not running, or no dashboard published
    for (const p of [plane('ready', {}, null, url), plane('suspended', done, null, url), plane('ready', done)]) {
      const other = render(<PlaneCard plane={p} />)
      expect(other.container.textContent).not.toContain('Pair a browser')
      cleanup()
    }
  })

  it('says a stopped plane keeps its data', () => {
    const { container } = render(<PlaneCard plane={plane('suspended')} />)
    expect(container.textContent).toContain('Stopped')
    expect(container.textContent).toContain('data kept')
  })

  it('lets an admin get a setup code for a running plane, shown once', () => {
    const { container, getByRole } = render(
      <PlaneCard plane={plane('ready', { waiting_for_owner: true })} org="acme" isAdmin />,
    )
    expect(container.textContent).toContain('Waiting for you')
    expect(container.textContent).toContain('keep it to yourself')
    // The command line's way, beside the app's (the first-customer walk: without the app it was a dead end)
    expect(container.textContent).toContain(
      'fleetlayer plane root init --url https://acme.fleetlayer.cloud --kit-out fleetlayer-recovery-kit.txt',
    )
    fireEvent.click(getByRole('button', { name: 'Get a setup code' }))
    expect(mutate).toHaveBeenCalledTimes(1)
    const done = mutate.mock.calls[0][1] as { onSuccess: (c: unknown) => void }
    const code = `frs_${'q'.repeat(32)}`
    act(() => done.onSuccess({ setup_code: code, usable_at: '2026-12-06T10:01:30Z' }))
    expect(container.textContent).toContain(code)
    expect(container.textContent).toContain('It works from 10:01 UTC')
    expect(container.textContent).toContain('replaces this one within about a minute')
    expect(getByRole('button', { name: 'Get another setup code' })).toBeTruthy()
  })

  it('tells a member an admin sets it up, with no code to get', () => {
    const { container, queryByRole } = render(
      <PlaneCard plane={plane('ready', { waiting_for_owner: true })} org="acme" />,
    )
    expect(container.textContent).toContain('set up by an admin')
    expect(queryByRole('button')).toBeNull()
  })

  it('offers no code once the cell stops waiting for its owner', () => {
    const { container, queryByRole } = render(<PlaneCard plane={plane('ready')} org="acme" isAdmin />)
    expect(container.textContent).toContain('Running')
    expect(queryByRole('button')).toBeNull()
  })

  it('shows a set-up plane’s ID to compare, and no code', () => {
    const id = `fp_${'a'.repeat(26)}`
    const { container, queryByRole } = render(
      <PlaneCard plane={plane('ready', { plane_id: id, has_root: true })} org="acme" isAdmin />,
    )
    expect(container.textContent).toContain('Running')
    expect(container.textContent).toContain(id)
    expect(queryByRole('button', { name: /setup code/ })).toBeNull()
  })

  it('offers the setup code only to the admin who asked for the plane', () => {
    const waiting = { waiting_for_owner: true }
    const { container, queryByRole } = render(
      <PlaneCard plane={plane('ready', { ...waiting, codes_by: { name: 'Ada', you: false } })} org="acme" isAdmin />,
    )
    expect(container.textContent).toContain('waits for Ada, who asked for it')
    expect(queryByRole('button', { name: /setup code/ })).toBeNull()
    cleanup()
    const mine = render(
      <PlaneCard plane={plane('ready', { ...waiting, codes_by: { name: 'Ada', you: true } })} org="acme" isAdmin />,
    )
    expect(mine.getByRole('button', { name: 'Get a setup code' })).toBeTruthy()
  })

  it('says when a lapsed organization’s plane stops, and when a stopped one’s data goes', () => {
    const stopping = {
      ...plane('ready', { waiting_for_owner: true }),
      lapse: { suspended: false, stops_at: '2026-12-14T10:00:00Z' },
    }
    const { container, getByRole } = render(<PlaneCard plane={stopping} org="acme" isAdmin />)
    expect(getByRole('alert').textContent).toContain('It stops on 14 December 2026')
    expect(getByRole('link', { name: 'Choose a plan' }).getAttribute('href')).toBe('/acme/billing')
    expect(container.textContent).not.toContain('setup code')
    cleanup()
    const stopped = { ...plane('suspended'), lapse: { suspended: true, purge_at: '2027-01-13T10:00:00Z' } }
    const done = render(<PlaneCard plane={stopped} org="acme" />)
    expect(done.container.textContent).toContain('Its data is kept until 13 January 2027, then deleted.')
    expect(done.container.textContent).not.toContain('support@')
  })

  it('says when something is wrong on our side, and a failed plane only once', () => {
    const slow = render(<PlaneCard plane={{ ...plane('creating'), problem: 'slow' }} org="acme" />)
    expect(slow.getByRole('status').textContent).toContain('taking longer than it should to start')
    cleanup()
    const lost = render(<PlaneCard plane={{ ...plane('ready'), problem: 'lost' }} org="acme" />)
    expect(lost.getByRole('status').textContent).toContain('a problem on our side')
    cleanup()
    const failed = render(<PlaneCard plane={{ ...plane('failed'), problem: 'slow' }} org="acme" />)
    expect(failed.queryByRole('status')).toBeNull()
    expect(failed.container.textContent).toContain('Our team has been alerted')
  })

  it('shows a running plane’s address and ID as a QR code, and nothing before it has an ID', () => {
    const running = plane('ready', { plane_id: 'pl_7f3a', has_root: true })
    const { container } = render(<PlaneCard plane={running} org="acme" isAdmin />)
    expect(container.querySelector('svg title')?.textContent).toBe(
      'QR code for https://acme.fleetlayer.cloud/#plane=pl_7f3a',
    )
    expect(container.textContent).toContain('nothing secret')
    cleanup()
    const fresh = render(<PlaneCard plane={plane('ready', { waiting_for_owner: true })} org="acme" isAdmin />)
    expect(fresh.container.querySelector('svg title')).toBeNull()
    cleanup()
    const stopped = render(<PlaneCard plane={plane('suspended', { plane_id: 'pl_7f3a' })} org="acme" />)
    expect(stopped.container.querySelector('svg title')).toBeNull()
  })

  it('hands out the address the cell publishes, never one built from the name (sc-10918)', () => {
    const published = { address: 'acme.eu.cells.example', api_url: 'https://acme.eu.cells.example' }
    const running = { ...plane('ready', { plane_id: 'pl_7f3a', has_root: true }), ...published }
    const { container } = render(<PlaneCard plane={running} org="acme" isAdmin />)
    expect(container.querySelector('svg title')?.textContent).toBe(
      'QR code for https://acme.eu.cells.example/#plane=pl_7f3a',
    )
    expect(container.textContent).not.toContain('fleetlayer.cloud')
    cleanup()
    const waiting = { ...plane('ready', { waiting_for_owner: true }), ...published }
    const setup = render(<PlaneCard plane={waiting} org="acme" isAdmin />)
    expect(setup.container.textContent).toContain(
      'fleetlayer plane root init --url https://acme.eu.cells.example --kit-out fleetlayer-recovery-kit.txt',
    )
    expect(setup.container.textContent).not.toContain('fleetlayer.cloud')
  })
})
