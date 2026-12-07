import { afterEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { DevicePage, DeviceRequestDetails, type DeviceRequest } from '../pages/DevicePage'
import { renderLive, serve } from './live'

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  window.history.replaceState(null, '', '/')
})

const request: DeviceRequest = {
  label: 'Fleetlayer command-line sign-in',
  warning: 'Only approve this if you just ran fleetlayer login yourself.',
  requested_from: '203.0.113.7',
  requested_at: '2026-12-07T09:41:00Z',
  client: 'Fleetlayer Security Team: approve to keep your account',
}

// sc-10759: the server's label and warning lead; the name the request chose is a quoted detail, never the headline.
describe('a CLI sign-in waiting for approval', () => {
  it('leads with the server’s label and warning, and says where and when it was asked for', () => {
    render(<DeviceRequestDetails request={request} code="KQHT-WMRP" />)
    expect(screen.getByRole('heading', { name: request.label })).toBeTruthy()
    expect(screen.getByRole('alert').textContent).toContain(request.warning)
    expect(screen.getByText('203.0.113.7')).toBeTruthy()
    expect(screen.getByText('KQHT-WMRP')).toBeTruthy()
    expect(screen.getByText(/Dec 7, 2026/)).toBeTruthy()
  })

  it('shows the requester’s chosen name only as a quoted detail, not in bold or a heading', () => {
    const { container } = render(<DeviceRequestDetails request={request} code="KQHT-WMRP" />)
    expect(screen.queryByRole('heading', { name: new RegExp(request.client) })).toBeNull()
    expect(container.querySelector('strong')).toBeNull()
    expect(screen.getByText(/whoever asked chose this name/)).toBeTruthy()
  })

  it('warns when the code came in a link, which someone else may have sent', () => {
    render(<DeviceRequestDetails request={request} code="KQHT-WMRP" fromLink />)
    expect(screen.getByText('This code came in a link.')).toBeTruthy()
    cleanup()
    render(<DeviceRequestDetails request={request} code="KQHT-WMRP" />)
    expect(screen.queryByText('This code came in a link.')).toBeNull()
  })

  it('says so when the address is unknown', () => {
    render(<DeviceRequestDetails request={{ ...request, requested_from: null }} code="KQHT-WMRP" />)
    expect(screen.getByText('an unknown address')).toBeTruthy()
  })
})

describe('the CLI sign-in page', () => {
  it('looks up a typed code, and approving signs the CLI in', async () => {
    const sent = serve({
      'GET /api/ui/device/KQHT-WMRP': request,
      'POST /api/ui/device/KQHT-WMRP': [204, undefined],
    })
    renderLive(<DevicePage />)
    fireEvent.change(screen.getByLabelText('The code the terminal shows'), { target: { value: ' KQHT-WMRP ' } })
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }))
    expect(await screen.findByRole('heading', { name: request.label })).toBeTruthy()
    expect(screen.queryByText('This code came in a link.')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Approve' }))
    expect((await screen.findByRole('status')).textContent).toContain('You can go back to the terminal.')
    expect(sent[sent.length - 1]).toEqual({ method: 'POST', path: '/api/ui/device/KQHT-WMRP', body: { approve: true } })
  })

  it('warns about a code from a link, and denying leaves the CLI signed out', async () => {
    window.history.replaceState(null, '', '/device?code=KQHT-WMRP')
    const sent = serve({ 'GET /api/ui/device/KQHT-WMRP': request, 'POST /api/ui/device/KQHT-WMRP': [204, undefined] })
    renderLive(<DevicePage />)
    expect(await screen.findByText('This code came in a link.')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Deny' }))
    expect((await screen.findByRole('status')).textContent).toContain('The CLI wasn’t signed in.')
    expect(sent[sent.length - 1]?.body).toEqual({ approve: false })
  })

  it('says when no sign-in waits for the code, and why a decision failed', async () => {
    serve({
      'GET /api/ui/device/NOPE': [404, { error: 'not_found' }],
      'GET /api/ui/device/KQHT-WMRP': request,
      'POST /api/ui/device/KQHT-WMRP': [410, { description: 'It expired.' }],
    })
    renderLive(<DevicePage />)
    const input = screen.getByLabelText('The code the terminal shows')
    fireEvent.change(input, { target: { value: 'NOPE' } })
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }))
    expect(await screen.findByText(/No sign-in is waiting for that code/)).toBeTruthy()

    fireEvent.change(input, { target: { value: 'KQHT-WMRP' } })
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Approve' }))
    expect(await screen.findByText('It expired.')).toBeTruthy()
  })
})
