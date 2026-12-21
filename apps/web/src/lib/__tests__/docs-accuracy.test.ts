import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'

const web = join(__dirname, '../../..')
const read = (...path: string[]) => readFileSync(join(web, ...path), 'utf8')

/** The Mac chords in the app's own list of shortcuts (`SHORTCUTS` in `sheets.rs`). */
function appChords(): string[] {
  const source = read('../rune/src/sheets.rs')
  const table = source.slice(source.indexOf('pub const SHORTCUTS'))
  const list = table.slice(0, table.indexOf('];'))
  return [...list.matchAll(/\("[^"]+", "([^"]+)"\)/g)].flatMap((m) =>
    m[1].replaceAll('\\\\', '\\').split(/–| or /),
  )
}

/** Every chord in the shortcuts page's tables, one per cell or per "or" within one. */
function docChords(): Set<string> {
  const doc = read('content/docs/shortcuts.md').replaceAll('\\\\', '\\')
  const cells = doc
    .split('\n')
    .filter((line) => line.startsWith('|'))
    .flatMap((line) => line.split('|').map((cell) => cell.trim()))
  return new Set(cells.flatMap((cell) => cell.split(/, | or |–/)))
}

describe('docs', () => {
  it('list every shortcut the app has', () => {
    const documented = docChords()
    const chords = appChords()
    expect(chords.length).toBeGreaterThan(20)
    expect(chords.filter((c) => !documented.has(c))).toEqual([])
  })

  it('are served as the same markdown they render from', () => {
    for (const file of readdirSync(join(web, 'content/docs'))) {
      expect(read('public/docs', file), file).toBe(read('content/docs', file))
    }
  })
})
