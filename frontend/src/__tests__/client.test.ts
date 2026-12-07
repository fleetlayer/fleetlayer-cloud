import { afterEach, describe, expect, it, vi } from 'vitest'
import { act, renderHook } from '@testing-library/react'
import { ApiError, del, errorMessage, get, patch, post } from '../api/client'
import { appHost, appUrl } from '../lib/hosts'
import { useTheme } from '../lib/theme'
import { serve } from './live'

afterEach(() => {
  vi.unstubAllGlobals()
  document.head.querySelector('meta[name="fleetlayer-app-url"]')?.remove()
})

/** What a request threw, or null when it didn't. */
const caught = (p: Promise<unknown>) =>
  p.then(
    () => null,
    (e: unknown) => e as ApiError,
  )

describe('the API client', () => {
  it('sends JSON, asks for JSON, and reads an empty answer as nothing', async () => {
    const sent = serve({ 'POST /x': { ok: true }, 'PATCH /x': { n: 1 }, 'DELETE /x': [204, undefined], 'GET /x': [] })
    expect(await post('/x')).toEqual({ ok: true })
    expect(await patch('/x', { a: 1 })).toEqual({ n: 1 })
    expect(await del('/x')).toBeUndefined()
    expect(await get('/x')).toEqual([])
    expect(sent.map((s) => [s.method, s.body])).toEqual([
      ['POST', {}],
      ['PATCH', { a: 1 }],
      ['DELETE', undefined],
      ['GET', undefined],
    ])
    const init = vi.mocked(fetch).mock.calls[0][1]!
    expect(init.headers).toEqual({ Accept: 'application/json', 'Content-Type': 'application/json' })
    expect(vi.mocked(fetch).mock.calls[3][1]!.headers).toEqual({ Accept: 'application/json' })
  })

  it('makes an error of a refusal: the description, the code, or the status line', async () => {
    serve({
      'GET /described': [422, { error: 'invalid', description: 'Name is too long.' }],
      'GET /message': [400, { message: 'Bad input' }],
      'GET /code': [403, { error: 'forbidden' }],
    })
    const described = await caught(get('/described'))
    expect([described?.status, described?.code, described?.message]).toEqual([422, 'invalid', 'Name is too long.'])
    expect((await caught(get('/message')))?.message).toBe('Bad input')
    expect((await caught(get('/code')))?.message).toBe('forbidden')

    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('<html>', { status: 502 })))
    const html = await caught(get('/x'))
    expect([html?.status, html?.code, html?.message]).toEqual([502, null, 'Request failed (502)'])
  })

  it('says the connection failed in words a person reads', async () => {
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new TypeError('Failed to fetch')))
    await expect(get('/x')).rejects.toThrow("Couldn't reach Fleetlayer. Check your connection and try again.")
    expect(errorMessage(new Error('boom'))).toBe('boom')
    expect(errorMessage('boom')).toBe('Something went wrong')
  })
})

describe('the app’s address', () => {
  it('is this page’s origin unless the server names the app’s host', () => {
    expect(appUrl('/a')).toBe(`${location.origin}/a`)
    const meta = document.createElement('meta')
    meta.name = 'fleetlayer-app-url'
    meta.content = 'https://app.fleetlayer.test/'
    document.head.append(meta)
    expect(appUrl()).toBe('https://app.fleetlayer.test/')
    expect(appHost()).toBe('app.fleetlayer.test')
  })
})

describe('the theme', () => {
  it('starts from the stored choice, sets the page’s theme and stores it; system clears both', () => {
    localStorage.setItem('fleetlayer-theme', 'dark')
    const { result } = renderHook(() => useTheme())
    expect(result.current[0]).toBe('dark')
    act(() => result.current[1]('light'))
    expect(result.current[0]).toBe('light')
    expect(document.documentElement.dataset.theme).toBe('light')
    expect(localStorage.getItem('fleetlayer-theme')).toBe('light')
    act(() => result.current[1]('system'))
    expect(document.documentElement.dataset.theme).toBeUndefined()
    expect(localStorage.getItem('fleetlayer-theme')).toBeNull()
  })
})
