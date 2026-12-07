// sc-10923: the organization's page follows a plane on its way (refetching the list) until it settles.
import { describe, expect, it } from 'vitest'
import type { Plane, PlaneState } from '../api/types'
import { planeUnsettled } from '../api/plane-state'

function plane(state: PlaneState, extra: Partial<Plane> = {}, setup: Partial<Plane['setup']> = {}): Plane {
  return {
    id: 'p1',
    name: 'acme',
    address: 'acme.fleetlayer.cloud',
    region: 'eu',
    state,
    created_at: '2026-12-08T00:00:00Z',
    hooks_url: null,
    dashboard_url: null,
    setup: { plane_id: null, waiting_for_owner: false, has_root: false, ...setup },
    ...extra,
  }
}

describe('a plane the page follows', () => {
  it('is followed while it starts and until its owner sets it up', () => {
    expect(planeUnsettled(plane('requested'), true)).toBe(true)
    expect(planeUnsettled(plane('creating'), true)).toBe(true)
    expect(planeUnsettled(plane('ready', {}, { waiting_for_owner: true }), true)).toBe(true)
  })

  it('is left alone once set up, failed, stopped, or with a problem or lapse on it', () => {
    expect(planeUnsettled(plane('ready', {}, { plane_id: 'fp_x' }), true)).toBe(false)
    expect(planeUnsettled(plane('ready', {}, { has_root: true }), true)).toBe(false)
    expect(planeUnsettled(plane('failed'), true)).toBe(false)
    expect(planeUnsettled(plane('suspended'), true)).toBe(false)
    expect(planeUnsettled(plane('creating', { problem: 'slow' }), true)).toBe(false)
    expect(
      planeUnsettled(plane('ready', { lapse: { suspended: false, stops_at: '2026-12-15T00:00:00Z' } }), true),
    ).toBe(false)
  })

  it('is left alone while kept on a server where hosted planes don’t start yet', () => {
    expect(planeUnsettled(plane('requested'), false)).toBe(false)
  })
})
