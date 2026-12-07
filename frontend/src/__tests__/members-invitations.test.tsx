import { describe, expect, it, vi } from 'vitest'
import { fireEvent, render, within } from '@testing-library/react'
import type { Invitation } from '../api/types'

const resend = vi.fn()
const idle = { mutate: vi.fn(), isPending: false, error: null, variables: undefined }
vi.mock('../api/hooks', () => ({
  useInvite: () => idle,
  useRemoveMember: () => idle,
  useSetBillingOwner: () => idle,
  useUpdateMember: () => idle,
  useWithdrawInvitation: () => idle,
  useResendInvitation: () => ({ ...idle, mutate: resend }),
}))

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
