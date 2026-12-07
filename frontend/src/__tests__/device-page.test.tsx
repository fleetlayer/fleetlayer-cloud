import { afterEach, describe, expect, it } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'
import { DeviceRequestDetails, type DeviceRequest } from '../pages/DevicePage'

afterEach(cleanup)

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
