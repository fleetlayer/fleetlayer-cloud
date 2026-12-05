import { afterEach, describe, expect, it } from 'vitest'
import { cleanup, render } from '@testing-library/react'
import type { Plane, PlaneState } from '../api/types'
import { PlaneCard } from '../components/PlaneCard'

afterEach(cleanup)

const states: PlaneState[] = ['requested', 'creating', 'ready', 'failed', 'suspended']

describe('the plane card', () => {
  it('shows every state the API sends', () => {
    for (const state of states) {
      const plane = {
        id: 'p1',
        name: 'acme',
        address: 'acme.fleetlayer.cloud',
        region: 'eu',
        state,
        created_at: '2026-12-05T00:00:00Z',
      } as Plane
      const { container } = render(<PlaneCard plane={plane} />)
      expect(container.textContent).toContain('acme.fleetlayer.cloud')
      cleanup()
    }
  })

  it('says a stopped plane keeps its data', () => {
    const plane = {
      id: 'p1',
      name: 'acme',
      address: 'acme.fleetlayer.cloud',
      region: 'eu',
      state: 'suspended',
      created_at: '2026-12-05T00:00:00Z',
    } as Plane
    const { container } = render(<PlaneCard plane={plane} />)
    expect(container.textContent).toContain('Stopped')
    expect(container.textContent).toContain('data kept')
  })
})
