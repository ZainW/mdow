import { describe, expect, it } from 'vitest'
import { formatShortcut } from '../use-mod-key'

describe('formatShortcut', () => {
  it('writes shortcuts the way the app does', () => {
    expect(formatShortcut('⌘', 'K')).toBe('⌘K')
    expect(formatShortcut('Ctrl', 'F')).toBe('Ctrl+F')
  })

  it('returns key alone when mod is empty', () => {
    expect(formatShortcut('', 'K')).toBe('K')
  })
})
