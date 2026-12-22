import { describe, expect, it } from 'vitest'
import { centimetres, formatHeight, formatTime, hours, parseRepo, remark } from './reading-pile'

describe('reading pile', () => {
  it('measures a repo as paper and time', () => {
    const rfcs = { name: 'rust-lang/rfcs', files: 662, bytes: 9452228 }
    expect(formatHeight(centimetres(rfcs))).toBe('32 cm')
    expect(formatTime(hours(rfcs))).toBe('110 hours')
    expect(remark(hours(rfcs))).toContain('14 working days')
  })

  it('never says nothing takes no time or no paper', () => {
    const empty = { name: 'a/b', files: 1, bytes: 0 }
    expect(formatHeight(centimetres(empty))).toBe('1 mm')
    expect(formatTime(hours(empty))).toBe('1 minute')
  })

  it('counts in the singular and rolls over units', () => {
    expect(formatTime(0.999)).toBe('1 hour')
    expect(formatHeight(99.7)).toBe('1.0 m')
    expect(remark(9)).toContain('2 working days')
    expect(remark(22 * 8)).toContain('22 working days')
    expect(remark(60 * 8)).toContain('3 months')
  })
})

describe('parseRepo', () => {
  it.each([
    'rust-lang/rfcs',
    ' https://github.com/rust-lang/rfcs ',
    'github.com/rust-lang/rfcs.git',
    'https://github.com/rust-lang/rfcs/tree/master/text',
  ])('reads %s', (typed) => {
    expect(parseRepo(typed)).toBe('rust-lang/rfcs')
  })

  it.each(['', 'rfcs', 'rust lang/rfcs', 'https://example.com/a/b'])('refuses %j', (typed) => {
    expect(parseRepo(typed)).toBeNull()
  })
})
