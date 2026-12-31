import { existsSync, readFileSync } from 'node:fs'
import { expect, it } from 'vitest'

it('lets browsers keep only the files Vite names after their contents', () => {
  const paths = readFileSync('public/_headers', 'utf8').match(/^[^\s#].*$/gm)
  expect(paths).toEqual(['/assets/*'])
  expect(existsSync('public/assets')).toBe(false)
})
