import { afterEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { me, renderLive, serve } from './live'

vi.mock('@tanstack/react-router', () => import('./router-stub'))

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

const { AccountPage } = await import('../pages/AccountPage')

const token = { id: 7, name: 'Deploy', prefix: 'flc_ab12', last_used_at: null, created_at: '2026-12-01T09:00:00Z' }

describe('the account page', () => {
  it('lists sign-in accounts and tokens, and shows a new token once', async () => {
    const sent = serve({
      'GET /api/ui/me': me({
        user: {
          name: 'Ada',
          email: 'ada@example.com',
          login: 'ada',
          identities: [{ forge: 'github', login: 'ada' }],
          avatar_url: null,
        },
      }),
      'GET /api/ui/me/tokens': { tokens: [token] },
      'POST /api/ui/me/tokens': { token: 'flc_secret_value' },
    })
    renderLive(<AccountPage />)
    expect(await screen.findByText('Signed in as @ada')).toBeTruthy()
    expect(screen.getByText('@ada')).toBeTruthy()
    expect(await screen.findByText('flc_ab12…')).toBeTruthy()

    fireEvent.change(screen.getByLabelText('Token name'), { target: { value: '  CI  ' } })
    fireEvent.click(screen.getByRole('button', { name: 'Create token' }))
    const once = await screen.findByRole('status')
    expect(within(once).getByText('flc_secret_value')).toBeTruthy()
    expect(within(once).getByText('It won’t be shown again.')).toBeTruthy()
    expect(sent.find((s) => s.method === 'POST')?.body).toEqual({ name: 'CI' })
    expect((screen.getByLabelText('Token name') as HTMLInputElement).value).toBe('')
  })

  it('names an unnamed token "Script", and says why a token was refused', async () => {
    const sent = serve({
      'GET /api/ui/me': me(),
      'GET /api/ui/me/tokens': { tokens: [] },
      'POST /api/ui/me/tokens': [422, { error: 'invalid', description: 'You have too many tokens.' }],
    })
    renderLive(<AccountPage />)
    expect(await screen.findByText('No tokens yet.')).toBeTruthy()
    expect(screen.getByText('None linked. You signed in with ada@example.com.')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Create token' }))
    expect(await screen.findByText('You have too many tokens.')).toBeTruthy()
    expect(sent.find((s) => s.method === 'POST')?.body).toEqual({ name: 'Script' })
  })

  it('deletes a token only after a second click, and can keep it', async () => {
    const sent = serve({
      'GET /api/ui/me': me(),
      'GET /api/ui/me/tokens': { tokens: [token] },
      'DELETE /api/ui/me/tokens/7': [204, undefined],
    })
    renderLive(<AccountPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Delete Deploy' }))
    fireEvent.click(screen.getByRole('button', { name: 'Keep' }))
    expect(sent.some((s) => s.method === 'DELETE')).toBe(false)

    fireEvent.click(screen.getByRole('button', { name: 'Delete Deploy' }))
    fireEvent.click(screen.getByRole('button', { name: 'Delete token' }))
    await waitFor(() => expect(sent.some((s) => s.method === 'DELETE' && s.path === '/api/ui/me/tokens/7')).toBe(true))
  })

  it('turns plan-change emails off, and shows the server’s refusal', async () => {
    const sent = serve({
      'GET /api/ui/me': me(),
      'GET /api/ui/me/tokens': { tokens: [] },
      'PATCH /api/ui/me/notifications': [500, { error: 'server', description: 'Try again later.' }],
    })
    renderLive(<AccountPage />)
    const box = (await screen.findByRole('checkbox', { name: 'Plan changes' })) as HTMLInputElement
    expect(box.checked).toBe(true)
    fireEvent.click(box)
    expect(await screen.findByText('Try again later.')).toBeTruthy()
    expect(sent.find((s) => s.method === 'PATCH')?.body).toEqual({ receipts: false })
  })

  it('says when the tokens could not be loaded', async () => {
    serve({ 'GET /api/ui/me': me(), 'GET /api/ui/me/tokens': [500, { description: 'Database unavailable' }] })
    renderLive(<AccountPage />)
    expect(await screen.findByText('Database unavailable')).toBeTruthy()
  })
})
