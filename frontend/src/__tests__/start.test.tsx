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
}))

vi.mock('@tanstack/react-query', () => ({ useQueryClient: () => ({ invalidateQueries: vi.fn() }) }))

const plane: Plane = {
  id: 'p1',
  name: 'acme',
  address: 'acme.fleetlayer.cloud',
  region: 'eu',
  state: 'requested',
  created_at: '2026-12-06T09:00:00Z',
}
const base: Planes = { planes: [], can_create: true, domain: 'fleetlayer.cloud', regions: [{ key: 'eu', label: 'EU (Germany)' }] }
let planes: Planes | null = base
const create = vi.fn()
const checked = vi.fn()

vi.mock('../api/hooks', () => ({
  useOrg: () => ({ data: { name: 'Acme', slug: 'acme' }, isPending: false, error: null }),
  usePlanes: () => ({ data: planes, isPending: false, error: null }),
  usePlaneName: (name: string) => {
    checked(name)
    return { data: name === 'acme' ? { available: true, problem: null } : { available: false, problem: 'that name is taken' }, isFetching: false }
  },
  useCreatePlane: () => ({ mutate: create, isPending: false, error: null }),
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
})
