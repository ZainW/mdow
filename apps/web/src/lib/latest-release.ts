import { getReleases } from './changelog'
import { GITHUB_URL } from './site'

export interface ReleaseInfo {
  /** Without the `v`, e.g. `2.2.0`. */
  version: string
  /** ISO date string, when the changelog knows it. */
  date: string | null
}

/**
 * Enough for a new connection to GitHub from the other side of the world. Don't go lower:
 * without an answer the changelog decides, and it can name a release that never came out.
 */
const WAIT_MS = 1000

/** Asks github.com, not api.github.com, whose hourly limit is shared by every site on Cloudflare. */
async function publishedVersion(): Promise<string | null> {
  try {
    const res = await fetch(`${GITHUB_URL}/releases/latest`, {
      method: 'HEAD',
      redirect: 'manual',
      signal: AbortSignal.timeout(WAIT_MS),
    })
    return res.headers.get('location')?.match(/\/releases\/tag\/v(\d+\.\d+\.\d+)$/)?.[1] ?? null
  } catch {
    return null
  }
}

/** A release's files are up within the hour after it's written in the changelog. */
const BUILD_MS = 3 * 60 * 60 * 1000

/**
 * The release to offer: the one GitHub has published or, when GitHub doesn't answer, the
 * changelog's newest that has had time to build.
 */
export async function latestRelease(): Promise<{ release: ReleaseInfo; confirmed: boolean }> {
  const releases = getReleases()
  const published = await publishedVersion()
  const built = releases.find((r) => r.date && Date.now() - Date.parse(r.date) > BUILD_MS)
  const version = published ?? (built ?? releases[0]).version.replace(/^v/, '')
  const date = releases.find((r) => r.version === `v${version}`)?.date ?? null
  return { release: { version, date }, confirmed: published !== null }
}
