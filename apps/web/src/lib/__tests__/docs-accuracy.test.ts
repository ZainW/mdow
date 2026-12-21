import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'

const web = join(__dirname, '../../..')
const read = (...path: string[]) => readFileSync(join(web, ...path), 'utf8')

describe('docs', () => {
  it('are served as the same markdown they render from', () => {
    for (const file of readdirSync(join(web, 'content/docs'))) {
      expect(read('public/docs', file), file).toBe(read('content/docs', file))
    }
  })
})
