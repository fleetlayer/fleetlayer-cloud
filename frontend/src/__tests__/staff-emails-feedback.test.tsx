import { afterEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, screen, waitFor } from '@testing-library/react'
import { renderLive, serve } from './live'
import { RequestBox } from '../components/RequestBox'

vi.mock('@tanstack/react-router', () => import('./router-stub'))

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

const { StaffEmailsPage } = await import('../pages/StaffEmailsPage')
const { StaffFeedbackPage } = await import('../pages/StaffFeedbackPage')

const preview = {
  label: 'Subscription ended',
  kind: 'subscription_ended',
  subject: "Acme's Fleetlayer subscription has ended",
  text: "Acme's subscription has ended, so it has no plan now and nothing more is charged.",
  html: '<p>Acme’s subscription has ended</p>',
}
const failed = {
  id: 3,
  kind: 'invitation',
  recipient: 'grace@example.com',
  org: 'acme',
  attempts: 5,
  last_error: 'Postmark answered 422',
  created_at: '2026-12-01T09:00:00Z',
  failed_at: '2026-12-01T10:00:00Z',
}

describe('the staff emails page', () => {
  it('shows each email as HTML or text, and retries or dismisses a failed one', async () => {
    const sent = serve({
      'GET /api/ui/staff/emails': { emails: [preview], failed: [failed] },
      'POST /api/ui/staff/emails/3/resolve': (body: unknown) =>
        (body as { action: string }).action === 'retry' ? [204, undefined] : [409, { description: 'Already sent.' }],
    })
    renderLive(<StaffEmailsPage />)
    expect(await screen.findByTitle('Plan changed')).toBeTruthy()
    expect(screen.getByText('Subject: Acme is now on the Fleetlayer Cloud plan')).toBeTruthy()
    expect(screen.getByText('can be turned off')).toBeTruthy()
    fireEvent.click(screen.getByRole('radio', { name: 'Text' }))
    expect(screen.getByText('Acme moved from No plan to the Fleetlayer Cloud plan.')).toBeTruthy()
    expect(screen.queryByTitle('Plan changed')).toBeNull()

    expect(screen.getByText(/acme, 5 attempts, failed .*: Postmark answered 422/)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(sent.some((s) => s.method === 'POST')).toBe(true))
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }))
    expect(await screen.findByText('Already sent.')).toBeTruthy()
    expect(sent.filter((s) => s.method === 'POST').map((s) => s.body)).toEqual([
      { action: 'retry' },
      { action: 'dismiss' },
    ])
  })
})

const feedback = {
  id: 1,
  title: 'The CLI hangs on sign-in',
  kind: 'bug',
  description: 'It waits forever.',
  impact: 'blocked',
  task: null,
  tool: 'fleetlayer login',
  error: null,
  suggestion: null,
  session: null,
  channel: 'api',
  client: 'claude-code',
  request_ids: ['req_1', 'req_2'],
  agent: { model: 'x' },
  user: { email: 'ada@example.com', name: 'Ada' },
  created_at: '2026-12-01T09:00:00Z',
  notified_at: null,
}

describe('the staff feedback page', () => {
  it('shows each piece with who sent it and the details it has', async () => {
    serve({
      'GET /api/ui/staff/feedback': {
        feedback: [
          feedback,
          {
            ...feedback,
            id: 2,
            user: null,
            client: null,
            request_ids: null,
            agent: null,
            notified_at: '2026-12-01T09:01:00Z',
          },
        ],
      },
    })
    renderLive(<StaffFeedbackPage />)
    const [first, second] = await screen.findAllByRole('heading', { name: 'The CLI hangs on sign-in' })
    const panel = first.closest('section')!
    expect(panel.textContent).toContain('Ada <ada@example.com> · api (claude-code)')
    expect(panel.textContent).toContain('not emailed yet')
    expect(panel.textContent).toContain('req_1, req_2')
    expect(panel.textContent).toContain('{"model":"x"}')
    expect(panel.textContent).not.toContain('Suggestion')
    const other = second.closest('section')!
    expect(other.textContent).toContain('unknown · api')
    expect(other.textContent).not.toContain('not emailed yet')
  })

  it('says when there is none', async () => {
    serve({ 'GET /api/ui/staff/feedback': { feedback: [] } })
    renderLive(<StaffFeedbackPage />)
    expect(await screen.findByText('No feedback yet')).toBeTruthy()
  })
})

describe('asking the team for something', () => {
  it('sends the text and says where the reply goes, or why it failed', async () => {
    const sent = serve({ 'POST /api/ui/requests': { email: 'ada@example.com' } })
    renderLive(<RequestBox />)
    const send = screen.getByRole('button', { name: 'Send' }) as HTMLButtonElement
    expect(send.disabled).toBe(true)
    fireEvent.change(screen.getByLabelText('What do you need from Fleetlayer?'), { target: { value: 'Slack alerts' } })
    fireEvent.click(send)
    expect((await screen.findByRole('status')).textContent).toContain('We’ll reply to ada@example.com.')
    expect(sent[0].body).toEqual({ text: 'Slack alerts' })
    cleanup()

    serve({ 'POST /api/ui/requests': [429, { description: 'Slow down.' }] })
    renderLive(<RequestBox title="Anything else?" />)
    fireEvent.change(screen.getByLabelText('Anything else?'), { target: { value: 'More' } })
    fireEvent.click(screen.getByRole('button', { name: 'Send' }))
    expect(await screen.findByText('Slow down.')).toBeTruthy()
  })
})
