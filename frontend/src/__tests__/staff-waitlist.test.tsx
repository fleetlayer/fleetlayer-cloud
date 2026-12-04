import type { AnchorHTMLAttributes, ReactNode } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { render } from '@testing-library/react'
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
  entries: [
    {
      id: 'a',
      email: 'ada@example.com',
      use_case: 'team',
      note: 'Six agents',
      handle: '@ada',
      source: 'form',
      github_login: null,
      created_at: '2026-12-01T09:00:00Z',
      confirmed_at: '2026-12-01T09:05:00Z',
    },
    {
      id: 'b',
      email: 'grace@example.com',
      use_case: null,
      note: null,
      handle: null,
      source: 'github',
      github_login: 'grace',
      created_at: '2026-12-02T09:00:00Z',
      confirmed_at: null,
    },
  ],
}
vi.mock('../api/hooks', () => ({ useStaffWaitlist: () => ({ data }) }))

const { StaffWaitlistPage } = await import('../pages/StaffWaitlistPage')

describe('the staff waitlist page', () => {
  it('shows the totals, every entry and a plain link to the CSV', () => {
    const { container, getByText } = render(<StaffWaitlistPage />)
    const totals = Array.from(container.querySelectorAll('.waitlist-totals dd')).map((d) => d.textContent)
    expect(totals).toEqual(['2', '1', '2'])
    expect(container.querySelectorAll('tbody tr')).toHaveLength(2)
    expect(getByText('A team')).toBeTruthy()
    expect(getByText('Not yet')).toBeTruthy()
    expect(getByText('Download CSV').getAttribute('href')).toBe('/staff/waitlist.csv')
  })
})
