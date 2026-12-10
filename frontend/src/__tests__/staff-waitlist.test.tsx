import type { AnchorHTMLAttributes, ReactNode } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { fireEvent, render, within } from '@testing-library/react'
import type { Waitlist } from '../api/types'

vi.mock('@tanstack/react-router', () => ({
  Link: ({ children, className }: AnchorHTMLAttributes<HTMLAnchorElement> & { children: ReactNode }) => (
    <a className={className} href="#">
      {children}
    </a>
  ),
}))
const data: Waitlist = {
  total: 2,
  confirmed: 1,
  last_7_days: 2,
  invited: 0,
  joined: 0,
  weeks: [
    { week: '2026-11-30', submitted: 4, confirmed: 3 },
    { week: '2026-11-23', submitted: 0, confirmed: 0 },
  ],
  entries: [
    {
      id: 'a',
      email: 'ada@example.com',
      use_case: 'team',
      note: 'Six agents',
      handle: '@ada',
      source: 'form',
      github_login: null,
      invited_to: null,
      created_at: '2026-12-01T09:00:00Z',
      confirmed_at: '2026-12-01T09:05:00Z',
      invited_at: null,
      invite_expires_at: null,
    },
    {
      id: 'b',
      email: 'grace@example.com',
      use_case: null,
      note: null,
      handle: null,
      source: 'github',
      github_login: 'grace',
      invited_to: 'Acme',
      created_at: '2026-12-02T09:00:00Z',
      confirmed_at: null,
      invited_at: null,
      invite_expires_at: null,
    },
  ],
}
const invite = vi.fn()
vi.mock('../api/hooks', () => ({
  useStaffWaitlist: () => ({ data }),
  useInviteFromWaitlist: () => ({ mutate: invite, isPending: false, isError: false }),
}))

const { StaffWaitlistPage } = await import('../pages/StaffWaitlistPage')

describe('the staff waitlist page', () => {
  it('shows the totals, every entry and a plain link to the CSV', () => {
    const { container, getByText } = render(<StaffWaitlistPage />)
    const totals = Array.from(container.querySelectorAll('.waitlist-totals dd')).map((d) => d.textContent)
    expect(totals).toEqual(['2', '1', '2', '0', '0'])
    expect(container.querySelectorAll('table:not(.waitlist-weeks) tbody tr')).toHaveLength(2)
    // Each week's joins against confirmations
    const weeks = Array.from(container.querySelectorAll('.waitlist-weeks tbody tr')).map((r) =>
      Array.from(r.querySelectorAll('td')).map((d) => d.textContent),
    )
    expect(weeks).toEqual([
      ['30 Nov 2026', '4', '3', '75%'],
      ['23 Nov 2026', '0', '0', '—'],
    ])
    expect(getByText('A team')).toBeTruthy()
    expect(getByText('Not yet')).toBeTruthy()
    // An organization's invitation that couldn't admit them: staff see who invited them (sc-10757)
    expect(getByText('Invited to Acme')).toBeTruthy()
    expect(getByText('Download CSV').getAttribute('href')).toBe('/staff/waitlist.csv')
  })

  it('invites a confirmed address, and nobody unconfirmed', () => {
    const { container } = render(<StaffWaitlistPage />)
    const buttons = within(container).getAllByText('Invite')
    expect(buttons).toHaveLength(1)
    fireEvent.click(buttons[0])
    expect(invite).toHaveBeenCalledWith('a')
  })
})
