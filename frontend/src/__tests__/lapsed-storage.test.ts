import { describe, expect, it } from 'vitest'
import { lapsedStorage } from '../components/Lapsed'

describe('a lapsed organization’s storage line', () => {
  it('says the packs of an unpaid subscription come back once its invoice is paid', () => {
    expect(lapsedStorage('unpaid', 2)).toBe('(none until the open invoice is paid, when its 2 storage packs come back)')
    expect(lapsedStorage('unpaid', 1)).toBe('(none until the open invoice is paid, when its 1 storage pack comes back)')
    expect(lapsedStorage('unpaid', 0)).toBe('(none until the open invoice is paid)')
  })

  it('says none until it subscribes when the trial or the subscription ended', () => {
    expect(lapsedStorage('trial', 0)).toBe('(none until it subscribes)')
    expect(lapsedStorage('ended', 0)).toBe('(none until it subscribes)')
    expect(lapsedStorage(null, 0)).toBe('(none until it subscribes)')
  })
})
