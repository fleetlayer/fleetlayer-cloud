import { afterEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render, within } from '@testing-library/react'
import type { Invitation, Member } from '../api/types'

const resend = vi.fn()
const leave = vi.fn()
vi.mock('@tanstack/react-router', () => ({ useNavigate: () => vi.fn() }))
const idle = { mutate: vi.fn(), isPending: false, error: null, variables: undefined }
vi.mock('../api/hooks', () => ({
  useInvite: () => idle,
  useLeaveOrg: () => ({ ...idle, mutate: leave }),
  useRemoveMember: () => idle,
  useSetBillingOwner: () => idle,
  useUpdateMember: () => idle,
  useWithdrawInvitation: () => idle,
  useResendInvitation: () => ({ ...idle, mutate: resend }),
}))

afterEach(cleanup)

const { Members } = await import('../components/Members')

const soon = new Date(Date.now() + 3 * 86400_000).toISOString()
const invitations: Invitation[] = [
  {
    id: 'live',
    invitee: 'ada@example.com',
    role: 'member',
    created_at: '2026-12-01T09:00:00Z',
    expires_at: soon,
    expired: false,
  },
  {
    id: 'old',
    invitee: '@grace (GitHub)',
    role: 'read',
    created_at: '2026-11-01T09:00:00Z',
    expires_at: '2026-11-08T09:00:00Z',
    expired: true,
  },
]

describe('pending invitations on the members list', () => {
  it('tells admins of a subscribed organization what a new member costs', () => {
    const paying = render(<Members org="acme" members={[]} invitations={[]} isAdmin subscribed />)
    expect(paying.container.textContent).toContain('Nothing is charged when they join')
    paying.unmount()
    const trial = render(<Members org="acme" members={[]} invitations={[]} isAdmin />)
    expect(trial.container.textContent).not.toContain('Nothing is charged when they join')
  })

  it('shows when each expires, and admins send an expired one again', () => {
    const { container } = render(<Members org="acme" members={[]} invitations={invitations} isAdmin />)
    const rows = container.querySelectorAll('tbody tr')
    expect(rows[0].textContent).toContain('Expires in 3 days')
    expect(within(rows[1] as HTMLElement).getByText('Expired')).toBeTruthy()
    fireEvent.click(within(rows[1] as HTMLElement).getByText('Send again'))
    expect(resend).toHaveBeenCalledWith('old')
    expect(within(rows[0] as HTMLElement).getByText('Resend')).toBeTruthy()
  })

  it('says when someone new it invites waits for staff', () => {
    const waiting = [{ ...invitations[0], waits_for_staff: true }, invitations[1]]
    const { container } = render(<Members org="acme" members={[]} invitations={waiting} isAdmin />)
    const rows = container.querySelectorAll('tbody tr')
    expect(rows[0].textContent).toContain('they wait on the waitlist until we let them in')
    expect(rows[1].textContent).not.toContain('waitlist')
  })

  it('shows members no buttons', () => {
    const { container } = render(<Members org="acme" members={[]} invitations={invitations} isAdmin={false} />)
    expect(within(container).queryByText('Resend')).toBeNull()
  })
})

const person = (id: string, over: Partial<Member>): Member => ({
  id,
  name: id,
  email: null,
  avatar_url: null,
  login: id,
  identities: [],
  role: 'member',
  source: 'invite',
  since: '2026-12-01T09:00:00Z',
  ...over,
})

describe('the billing owner and leaving (sc-10760)', () => {
  it('only the billing owner hands the billing on, and they cannot leave', () => {
    const members = [
      person('grace', { role: 'admin', billing_owner: true, you: true }),
      person('ada', { role: 'admin' }),
    ]
    const { getByRole, queryByRole } = render(<Members org="acme" members={members} invitations={[]} isAdmin />)
    expect(getByRole('button', { name: 'Make billing owner' })).toBeTruthy()
    expect(queryByRole('button', { name: 'Leave' })).toBeNull()
  })

  it('an admin who is not the owner cannot hand it on or change the owner, and leaves after confirming', () => {
    const members = [
      person('grace', { role: 'admin', billing_owner: true }),
      person('ada', { role: 'admin', you: true }),
    ]
    const { getByRole, queryByRole, queryByLabelText } = render(
      <Members org="acme" members={members} invitations={[]} isAdmin />,
    )
    expect(queryByRole('button', { name: 'Make billing owner' })).toBeNull()
    expect(queryByLabelText('Role for grace')).toBeNull()
    expect(queryByLabelText('Role for ada')).toBeTruthy()
    fireEvent.click(getByRole('button', { name: 'Leave' }))
    fireEvent.click(getByRole('button', { name: 'Leave' }))
    expect(leave).toHaveBeenCalledOnce()
  })
})
