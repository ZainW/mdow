import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'

const root = join(__dirname, '../../../../..')
const read = (path: string) => readFileSync(join(root, path), 'utf8')

function packageVersion(): string {
  return JSON.parse(read('package.json')).version
}

function cargoTomlVersion(): string | undefined {
  const packageSection = read('apps/rune/Cargo.toml')
    .split(/^\[/m)
    .find((section) => section.startsWith('package]'))
  return packageSection?.match(/^version\s*=\s*"([^"]+)"/m)?.[1]
}

function cargoLockVersion(): string | undefined {
  const entry = read('apps/rune/Cargo.lock')
    .split('[[package]]')
    .find((section) => /^name = "mdow"$/m.test(section))
  return entry?.match(/^version = "([^"]+)"/m)?.[1]
}

function changelogSections(): string[] {
  const body = read('apps/web/content/changelog.md')
    .replace(/^---[\s\S]*?---\n/, '')
    .replace(/^\s*# .*\n+/, '')
  return body.split(/^## /m).filter((section) => section.trim())
}

describe('release files', () => {
  it('keep the same version in package.json, Cargo.toml and Cargo.lock', () => {
    const version = packageVersion()
    expect(
      cargoTomlVersion(),
      'Set `version` in apps/rune/Cargo.toml to match the root package.json',
    ).toBe(version)
    expect(
      cargoLockVersion(),
      'Run `cargo check` in apps/rune so Cargo.lock records the new mdow version',
    ).toBe(version)
  })

  it('keep the newest changelog entry marked and in sync with the RSS feed', () => {
    const version = packageVersion()
    const sections = changelogSections()
    const versions = sections.map((section) => section.split('\n')[0].trim())
    expect(
      versions[0],
      `Add \`## v${version}\` as the newest section in apps/web/content/changelog.md`,
    ).toBe(`v${version}`)

    const marked = sections
      .filter((section) =>
        section
          .split('\n')
          .slice(1)
          .some((line) => line.trim() === 'Latest release.'),
      )
      .map((section) => section.split('\n')[0].trim())
    expect(
      marked,
      'Put `Latest release.` only under the newest version in apps/web/content/changelog.md',
    ).toEqual([`v${version}`])

    const bullets = sections[0].split('\n').filter((line) => line.startsWith('- '))
    expect(
      bullets.length,
      `Write the v${version} section as \`- \` bullets in apps/web/content/changelog.md`,
    ).toBeGreaterThan(0)

    const rssVersions = [
      ...read('apps/web/public/changelog/rss.xml').matchAll(
        /<guid isPermaLink="false">([^<]+)<\/guid>/g,
      ),
    ].map((match) => match[1])
    expect(
      rssVersions,
      'Run `pnpm run --filter web generate:static` to refresh apps/web/public/changelog/rss.xml',
    ).toEqual(versions)
  })
})
