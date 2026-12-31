import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { downloadUrl, PLATFORM_SCRIPT, SYSTEMS } from './download-links'

function platformFor(userAgent: string, maxTouchPoints = 0): string | undefined {
  vi.stubGlobal('navigator', { userAgent, maxTouchPoints })
  new Function(PLATFORM_SCRIPT)()
  return document.documentElement.dataset.platform
}

afterEach(() => {
  vi.unstubAllGlobals()
  delete document.documentElement.dataset.platform
})

describe('PLATFORM_SCRIPT', () => {
  it('detects macOS', () => {
    expect(platformFor('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)')).toBe('mac')
  })

  it('detects Linux', () => {
    expect(platformFor('Mozilla/5.0 (X11; Linux x86_64)')).toBe('linux')
  })

  it('keeps a Linux laptop with a touchscreen on Linux', () => {
    expect(platformFor('Mozilla/5.0 (X11; Linux x86_64)', 10)).toBe('linux')
  })

  it.each([
    ['iPhone', 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)', 5],
    ['Android', 'Mozilla/5.0 (Linux; Android 15; Pixel 9)', 5],
    ['iPad with a Mac user agent', 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)', 5],
  ])('treats %s as mobile', (_, userAgent, touchPoints) => {
    expect(platformFor(userAgent, touchPoints)).toBe('mobile')
  })

  it('detects Windows, with a touchscreen or without', () => {
    const windows = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)'
    expect(platformFor(windows)).toBe('windows')
    expect(platformFor(windows, 10)).toBe('windows')
  })

  it('leaves other systems unset', () => {
    expect(platformFor('Mozilla/5.0 (X11; CrOS x86_64 14541.0.0)')).toBeUndefined()
  })
})

describe('downloadUrl', () => {
  it('has each system’s own file', () => {
    const base = 'https://github.com/ZainW/mdow/releases/download/v2.2.0'
    expect(downloadUrl('2.2.0', 'mac')).toBe(`${base}/Mdow-2.2.0-macOS-Apple-Silicon.zip`)
    expect(downloadUrl('2.2.0', 'windows')).toBe(`${base}/Mdow-2.2.0-Windows-x64-Setup.exe`)
    expect(downloadUrl('2.2.0', 'linux')).toBe(`${base}/Mdow-2.2.0-Linux-x64.AppImage`)
  })

  const workflow = readFileSync(
    join(__dirname, '../../../../.github/workflows/release.yml'),
    'utf8',
  )
  const published = workflow.match(/FILES=\(([^)]*)\)/)?.[1] ?? ''

  it.each(SYSTEMS)('links straight to the file the release has for $label', ({ id }) => {
    const [base, file] = downloadUrl('$VERSION', id).split(/\/(?=[^/]*$)/)
    expect(base).toBe('https://github.com/ZainW/mdow/releases/download/v$VERSION')
    expect(published).toContain(`"${file}"`)
  })
})
