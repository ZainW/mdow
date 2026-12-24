import { getReleases } from './changelog'
import { GITHUB_URL } from './site'

export interface ReleaseInfo {
  /** Without the `v`, e.g. `2.2.0`. */
  version: string
  /** ISO date string, when the changelog knows it. */
  date: string | null
}

/** Asks github.com, not api.github.com, whose hourly limit is shared by every site on Cloudflare. */
async function publishedVersion(): Promise<string | null> {
  try {
    const res = await fetch(`${GITHUB_URL}/releases/latest`, {
      method: 'HEAD',
      redirect: 'manual',
      signal: AbortSignal.timeout(2000),
    })
    return res.headers.get('location')?.match(/\/releases\/tag\/v(\d+\.\d+\.\d+)$/)?.[1] ?? null
  } catch {
    return null
  }
}

/**
 * The release to offer. The changelog names a version while its files are still building, so
 * GitHub decides, and the changelog is only asked when GitHub doesn't answer.
 */
export async function latestRelease(): Promise<{ release: ReleaseInfo; confirmed: boolean }> {
  const releases = getReleases()
  const published = await publishedVersion()
  const version = published ?? releases[0].version.replace(/^v/, '')
  const date = releases.find((r) => r.version === `v${version}`)?.date ?? null
  return { release: { version, date }, confirmed: published !== null }
}
