import type { AnchorHTMLAttributes, ReactNode } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render } from '@testing-library/react'
import type { Plane, Planes } from '../api/types'

vi.mock('@tanstack/react-router', () => ({
  Link: ({ children, className }: AnchorHTMLAttributes<HTMLAnchorElement> & { children: ReactNode }) => (
    <a className={className} href="#">
      {children}
    </a>
  ),
  getRouteApi: () => ({ useParams: () => ({ org: 'acme' }) }),
  useNavigate: () => navigate,
}))

vi.mock('@tanstack/react-query', () => ({ useQueryClient: () => ({ invalidateQueries: vi.fn() }) }))

const plane: Plane = {
  id: 'p1',
  name: 'acme',
  address: 'acme.fleetlayer.cloud',
  region: 'eu',
  state: 'requested',
  created_at: '2026-12-06T09:00:00Z',
  hooks_url: null,
  dashboard_url: null,
  setup: { plane_id: null, waiting_for_owner: false, has_root: false },
}
const base: Planes = {
  planes: [],
  can_create: true,
  self_hosted: false,
  hosted_open: false,
  domain: 'fleetlayer.cloud',
  regions: [{ key: 'eu', label: 'EU (Germany)' }],
}
let planes: Planes | null = base
const create = vi.fn()
const choose = vi.fn()
const navigate = vi.fn()
const checked = vi.fn()

vi.mock('../api/hooks', () => ({
  useOrg: () => ({ data: { name: 'Acme', slug: 'acme' }, isPending: false, error: null }),
  usePlanes: () => ({ data: planes, isPending: false, error: null }),
  usePlaneName: (name: string) => {
    checked(name)
    return {
      data: name === 'acme' ? { available: true, problem: null } : { available: false, problem: 'that name is taken' },
      isFetching: false,
    }
  },
  useCreatePlane: () => ({ mutate: create, isPending: false, error: null }),
  usePlaneChoice: () => ({ mutate: choose, isPending: false, error: null }),
}))

const { StartPage } = await import('../pages/StartPage')

describe('the getting-started page', () => {
  afterEach(cleanup)

  it('asks for a hosted plane once its name is free', () => {
    vi.useFakeTimers()
    planes = base
    const { getByLabelText, getByRole, getByText, queryByRole } = render(<StartPage />)
    const input = getByLabelText('Name') as HTMLInputElement
    const submit = getByRole('button', { name: 'Keep this name' }) as HTMLButtonElement
    expect(submit.disabled).toBe(true)
    // The name ends up in public certificate logs: said before it's chosen, and tied to the field
    expect(input.getAttribute('aria-describedby')).toBe('plane-name-hint')
    expect(document.getElementById('plane-name-hint')?.textContent).toContain('The name is public')

    fireEvent.change(input, { target: { value: 'Taken Name' } })
    expect(input.value).toBe('taken-name')
    act(() => vi.advanceTimersByTime(400))
    expect(getByRole('alert').textContent).toBe('that name is taken')
    expect(submit.disabled).toBe(true)

    fireEvent.change(input, { target: { value: 'acme' } })
    act(() => vi.advanceTimersByTime(400))
    expect(queryByRole('alert')).toBeNull()
    expect(getByText('Available.')).toBeTruthy()
    expect(submit.disabled).toBe(false)
    fireEvent.click(submit)
    expect(create).toHaveBeenCalledWith({ name: 'acme', region: 'eu' }, expect.anything())
    vi.useRealTimers()
  })

  it('points self-hosters at the guide', () => {
    planes = base
    const { getByText, queryByLabelText } = render(<StartPage />)
    fireEvent.click(getByText('Self-hosted'))
    expect(queryByLabelText('Name')).toBeNull()
    expect(getByText('Open the guide').getAttribute('href')).toBe('https://fleetlayer.ai/docs/getting-started/')
    fireEvent.click(getByText('I run my own'))
    expect(choose).toHaveBeenCalledWith(true, expect.anything())
  })

  it('remembers a self-hosted organization, and lets an admin change it', () => {
    planes = { ...base, self_hosted: true }
    const { getByText, queryByLabelText } = render(<StartPage />)
    expect(getByText('You run your own control plane')).toBeTruthy()
    expect(queryByLabelText('Name')).toBeNull()
    fireEvent.click(getByText('Choose hosted instead'))
    expect(choose).toHaveBeenCalledWith(false)
  })

  it('shows the plane once there is one, and tells members an admin chooses', () => {
    planes = { ...base, planes: [plane], can_create: false }
    const shown = render(<StartPage />)
    expect(shown.getByText('acme.fleetlayer.cloud')).toBeTruthy()
    expect(shown.getByText('Name kept')).toBeTruthy()
    shown.unmount()

    planes = { ...base, can_create: false }
    const member = render(<StartPage />)
    expect(member.getByText('An admin of Acme chooses where its control plane runs.')).toBeTruthy()
  })

  it('says a kept name starts within minutes only where hosted planes start (sc-10922)', () => {
    planes = base
    const closed = render(<StartPage />)
    expect(closed.container.textContent).toContain('Hosted planes aren’t running yet.')
    closed.unmount()

    planes = { ...base, hosted_open: true }
    const open = render(<StartPage />)
    expect(open.container.textContent).not.toContain('aren’t running yet')
    expect(open.container.textContent).toContain('your plane starts at that address within a few minutes')
    open.unmount()

    planes = { ...base, hosted_open: true, planes: [plane], can_create: false }
    const kept = render(<StartPage />)
    expect(kept.getByText('Yours starts at this address within a few minutes.')).toBeTruthy()
  })
})
