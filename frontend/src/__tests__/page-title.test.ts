// Each screen's tab title (components/PageTitle.tsx): its own name, then the organization's, then Fleetlayer.
import { describe, expect, it } from 'vitest'
import { titleOf } from '../components/PageTitle'

describe('a tab title', () => {
  it('ends in Fleetlayer, after whatever parts there are', () => {
    expect(titleOf('Billing', 'Acme')).toBe('Billing · Acme · Fleetlayer')
    expect(titleOf(undefined, 'Acme')).toBe('Acme · Fleetlayer')
    expect(titleOf()).toBe('Fleetlayer')
  })
})
