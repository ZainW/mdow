import { describe, expect, it } from 'vitest'
import { parseRelease } from './github-releases'

const sample = {
  tag_name: 'v1.18.0',
  name: 'v1.18.0',
  published_at: '2026-04-26T10:00:00Z',
  html_url: 'https://github.com/ZainW/mdow/releases/tag/v1.18.0',
  assets: [
    {
      name: 'Mdow-Rune-1.18.0.zip',
      browser_download_url: 'https://example.test/Mdow-Rune-1.18.0.zip',
    },
  ],
}

function asset(name: string, url: string) {
  return { name, browser_download_url: url }
}

function releaseWithAssets(assets: (typeof sample.assets)[number][]) {
  return { ...sample, assets }
}

describe('parseRelease', () => {
  it('extracts release metadata and the Mac archive under its name before 2.0', () => {
    const result = parseRelease(sample)!
    expect(result.version).toBe('1.18.0')
    expect(result.htmlUrl).toBe('https://github.com/ZainW/mdow/releases/tag/v1.18.0')
    expect(result.publishedAt).toBe('2026-04-26T10:00:00Z')
    expect(result.assets.mac).toBe('https://example.test/Mdow-Rune-1.18.0.zip')
  })

  it('ignores the unversioned Mac alias, update feed, and archive checksum', () => {
    const parsed = parseRelease(
      releaseWithAssets([
        asset('Mdow.zip', 'alias'),
        asset('mdow-appcast.xml', 'feed'),
        asset('Mdow-2.0.0.zip.sha256', 'checksum'),
      ]),
    )!
    expect(parsed.assets.mac).toBeNull()
  })

  it('ignores the retired Electron and Mdow Native archives', () => {
    const parsed = parseRelease(
      releaseWithAssets([
        asset('MdowNative-mac-beta.zip', 'gpui'),
        asset('Mdow-1.2.3-arm64-mac.zip', 'electron'),
        asset('Mdow-Setup-1.2.3.exe', 'exe'),
      ]),
    )!
    expect(parsed.assets).toEqual({ mac: null, windows: null, appImage: null })
  })

  it('finds each system under the names a release has now', () => {
    const parsed = parseRelease({
      ...sample,
      tag_name: 'v2.1.0',
      assets: [
        asset('Mdow-2.1.0-Linux-x64.AppImage', 'appimage'),
        asset('Mdow-2.1.0-macOS-Apple-Silicon.zip', 'mac'),
        asset('Mdow-2.1.0-Windows-x64-Setup.exe', 'windows'),
        asset('SHA256SUMS.txt', 'sums'),
      ],
    })!
    expect(parsed.assets).toEqual({ mac: 'mac', windows: 'windows', appImage: 'appimage' })
  })

  it('finds the Mac archive and the Linux AppImage under their 2.0 names', () => {
    const parsed = parseRelease({
      ...sample,
      tag_name: 'v2.0.0',
      assets: [
        asset('Mdow-2.0.0.ZIP', 'mac'),
        asset('Mdow-2.0.0-x86_64.AppImage', 'appimage'),
        asset('Mdow-2.0.0-linux-SHA256SUMS', 'sums'),
      ],
    })!
    expect(parsed.assets).toEqual({ mac: 'mac', windows: null, appImage: 'appimage' })
  })

  it('prefers the current Mac archive name to the one before 2.0', () => {
    const parsed = parseRelease(
      releaseWithAssets([
        asset('Mdow-Rune-2.0.0.zip', 'before 2.0'),
        asset('Mdow-2.0.0.zip', 'current'),
      ]),
    )!
    expect(parsed.assets.mac).toBe('current')
  })

  it('leaves Linux empty for a release without it', () => {
    const parsed = parseRelease(sample)!
    expect(parsed.assets.appImage).toBeNull()
  })

  it('strips the leading v from tag_name', () => {
    const result = parseRelease({ ...sample, tag_name: 'v9.9.9' })
    expect(result?.version).toBe('9.9.9')
  })

  it('returns null when no assets are present', () => {
    const result = parseRelease({ ...sample, assets: [] })
    expect(result).toBeNull()
  })
})
