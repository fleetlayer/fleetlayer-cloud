import { afterEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, screen, waitFor } from '@testing-library/react'
import { me, renderLive, serve } from './live'
import { navigate } from './router-stub'
import { keys } from '../api/hooks'

vi.mock('@tanstack/react-router', () => import('./router-stub'))

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  navigate.mockReset()
})

const { OrgsPage } = await import('../pages/OrgsPage')

describe('the organizations page', () => {
  it('lists the organizations with their role and plan, and a new one opens the form', async () => {
    serve({})
    renderLive(<OrgsPage />, [[keys.me, me()]])
    const row = screen.getByRole('link', { name: /Acme/ })
    expect(row.getAttribute('href')).toBe('/acme')
    expect(row.textContent).toContain('admin')
    expect(screen.getByText('Signed in as ada@example.com')).toBeTruthy()
    expect(screen.queryByLabelText('Name')).toBeNull()

    fireEvent.click(screen.getByRole('button', { name: 'New organization' }))
    expect(screen.getByRole('heading', { name: 'New organization' })).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByLabelText('Name')).toBeNull()
  })

  it('creates the first organization, its slug following the name, and goes to it', async () => {
    const sent = serve({ 'POST /api/ui/orgs': { slug: 'northwind-labs' }, 'GET /api/ui/me': me() })
    renderLive(<OrgsPage />, [[keys.me, me({ organizations: [] })]])
    expect(screen.getByRole('heading', { name: 'Create your first organization' })).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Cancel' })).toBeNull()

    fireEvent.change(screen.getByLabelText('Name'), { target: { value: '  Northwind Labs!  ' } })
    expect((screen.getByLabelText('Slug') as HTMLInputElement).value).toBe('northwind-labs')
    fireEvent.click(screen.getByRole('button', { name: 'Create organization' }))
    await waitFor(() => expect(navigate).toHaveBeenCalledWith({ to: '/$org', params: { org: 'northwind-labs' } }))
    expect(sent[0]).toEqual({
      method: 'POST',
      path: '/api/ui/orgs',
      body: { name: 'Northwind Labs!', slug: 'northwind-labs' },
    })
  })

  it('refuses a slug with other characters, and shows the server’s refusal', async () => {
    serve({ 'POST /api/ui/orgs': [409, { error: 'taken', description: 'That slug is taken.' }] })
    renderLive(<OrgsPage />, [[keys.me, me({ organizations: [] })]])
    fireEvent.change(screen.getByLabelText('Name'), { target: { value: 'Acme' } })
    fireEvent.change(screen.getByLabelText('Slug'), { target: { value: 'Acme Corp' } })
    expect(screen.getByText('Use lowercase letters, digits and dashes.')).toBeTruthy()
    const submit = screen.getByRole('button', { name: 'Create organization' }) as HTMLButtonElement
    expect(submit.disabled).toBe(true)

    fireEvent.change(screen.getByLabelText('Slug'), { target: { value: 'acme' } })
    fireEvent.click(submit)
    expect((await screen.findByRole('alert')).textContent).toBe('That slug is taken.')
    expect(navigate).not.toHaveBeenCalled()
  })

  it('asks how they heard about Fleetlayer, and Skip answers it', async () => {
    const sent = serve({ 'POST /api/ui/me/heard-about': [204, undefined], 'GET /api/ui/me': me() })
    const options = [{ key: 'github', label: 'GitHub', short_label: 'GitHub', detail_label: null }]
    renderLive(<OrgsPage />, [[keys.me, me({ heard_about_pending: true, heard_about_options: options })]])
    expect(screen.getByText('How did you hear about Fleetlayer?')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Skip' }))
    await waitFor(() => expect(sent[0]).toMatchObject({ path: '/api/ui/me/heard-about', body: { skip: true } }))
  })
})
