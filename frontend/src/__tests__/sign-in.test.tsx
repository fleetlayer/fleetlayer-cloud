import { afterEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, screen, waitFor } from '@testing-library/react'
import { renderLive, serve } from './live'
import { SignIn } from '../components/SignIn'
import { TermsGate } from '../components/TermsGate'
import type { Terms } from '../api/types'

vi.mock('@tanstack/react-router', () => import('./router-stub'))

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

describe('signing in', () => {
  it('offers each sign-in the server has, the first forge as the main button, with where to return', async () => {
    serve({ 'GET /auth/providers': { forges: ['google', 'github', 'gitlab'], email: true, dev_login: false } })
    renderLive(<SignIn returnTo="/device?code=AB-CD" />)
    const google = await screen.findByRole('link', { name: 'Sign in with Google' })
    expect(google.className).toContain('btn-primary')
    expect(google.getAttribute('href')).toBe(`${location.origin}/auth/google?return_to=%2Fdevice%3Fcode%3DAB-CD`)
    expect(screen.getByRole('link', { name: 'Sign in with GitHub' }).className).toContain('btn-secondary')
    expect(screen.queryByText(/GitLab/)).toBeNull()

    const form = screen.getByRole('button', { name: 'Email me a link' }).closest('form')!
    expect(form.getAttribute('action')).toBe(`${location.origin}/auth/email`)
    expect((form.querySelector('input[name="return_to"]') as HTMLInputElement).value).toBe('/device?code=AB-CD')
    expect(screen.queryByText('Development sign-in')).toBeNull()
  })

  it('signs in with the development sign-in, and says why it was refused', async () => {
    const sent = serve({
      'GET /auth/providers': { forges: [], dev_login: true },
      'POST /auth/dev-login': [403, { description: 'Development sign-in is off.' }],
    })
    renderLive(<SignIn compact />)
    const email = await screen.findByLabelText('Development sign-in')
    fireEvent.change(email, { target: { value: ' ada@example.com ' } })
    fireEvent.click(screen.getByRole('button', { name: 'Sign in' }))
    expect(await screen.findByText('Development sign-in is off.')).toBeTruthy()
    expect(sent.find((s) => s.method === 'POST')?.body).toEqual({ email: 'ada@example.com' })
  })

  it('says when no sign-in is set up, or the server can’t be reached', async () => {
    serve({ 'GET /auth/providers': { forges: [], dev_login: false } })
    renderLive(<SignIn />)
    expect(await screen.findByText(/No sign-in method is configured/)).toBeTruthy()
    cleanup()

    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new TypeError('Failed to fetch')))
    renderLive(<SignIn />)
    expect(await screen.findByText("Couldn't reach the server to sign in. Is it running?")).toBeTruthy()
  })
})

const terms: Terms = {
  version: '2026-12-07',
  terms_url: 'https://fleetlayer.test/terms',
  privacy_url: 'https://fleetlayer.test/privacy',
  dpa_url: null,
  changes_url: 'https://fleetlayer.test/changes',
  accepted: false,
  accepted_before: null,
}

describe('the terms to accept', () => {
  it('asks a new person to accept this version, and sends it', async () => {
    const sent = serve({ 'POST /api/ui/terms': [204, undefined] })
    renderLive(<TermsGate terms={terms} />)
    expect(screen.getByRole('heading', { name: 'Before you start' })).toBeTruthy()
    expect(screen.getByRole('link', { name: 'Terms of service' }).getAttribute('href')).toBe(terms.terms_url)
    expect(screen.queryByText('See what changed')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Accept and continue' }))
    await waitFor(() => expect(sent[0]).toMatchObject({ path: '/api/ui/terms', body: { version: '2026-12-07' } }))
  })

  it('tells someone who accepted before that they changed, and why accepting failed', async () => {
    serve({ 'POST /api/ui/terms': [409, { description: 'A newer version is out: reload the page.' }] })
    renderLive(<TermsGate terms={{ ...terms, accepted_before: '2026-11-01' }} />)
    expect(screen.getByRole('heading', { name: 'Our terms have changed' })).toBeTruthy()
    expect(screen.getByRole('link', { name: 'See what changed' }).getAttribute('href')).toBe(terms.changes_url)
    fireEvent.click(screen.getByRole('button', { name: 'Accept and continue' }))
    expect((await screen.findByRole('alert')).textContent).toBe('A newer version is out: reload the page.')
  })
})
