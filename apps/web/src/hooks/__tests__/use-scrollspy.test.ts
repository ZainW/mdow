import { act, renderHook } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useScrollspy } from '../use-scrollspy'

const PAGE_HEIGHT = 3000
const VIEWPORT = 800
const HEADINGS = { a: 200, b: 1000, c: 2700 }
const ids = Object.keys(HEADINGS)

function scrollTo(y: number) {
  vi.stubGlobal('scrollY', y)
  act(() => {
    window.dispatchEvent(new Event('scroll'))
  })
}

describe('useScrollspy', () => {
  beforeEach(() => {
    vi.stubGlobal('scrollY', 0)
    vi.stubGlobal('innerHeight', VIEWPORT)
    Object.defineProperty(document.documentElement, 'scrollHeight', {
      configurable: true,
      value: PAGE_HEIGHT,
    })
    document.body.innerHTML = ids.map((id) => `<h2 id="${id}"></h2>`).join('')
    for (const [id, top] of Object.entries(HEADINGS)) {
      document.getElementById(id)!.getBoundingClientRect = () =>
        ({ top: top - window.scrollY }) as DOMRect
    }
  })

  it('returns null when no headings provided', () => {
    const { result } = renderHook(() => useScrollspy([]))
    expect(result.current).toBeNull()
  })

  it('marks the first section before any heading is reached', () => {
    const { result } = renderHook(() => useScrollspy(ids))
    expect(result.current).toBe('a')
  })

  it('gives the same section at a position whichever way it was reached', () => {
    const { result } = renderHook(() => useScrollspy(ids))
    scrollTo(950)
    expect(result.current).toBe('b')
    scrollTo(700)
    expect(result.current).toBe('a')
    scrollTo(950)
    expect(result.current).toBe('b')
  })

  it('marks the last section at the end of the page, even if its heading is low', () => {
    const { result } = renderHook(() => useScrollspy(ids))
    scrollTo(PAGE_HEIGHT - VIEWPORT)
    expect(result.current).toBe('c')
  })
})
