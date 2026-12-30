import { waitUntil } from 'cloudflare:workers'
import { getReleases } from './changelog'
import { SITE_URL } from './seo'
import { GITHUB_URL } from './site'

export interface ReleaseInfo {
  /** Without the `v`, e.g. `2.2.0`. */
  version: string
  /** ISO date string, when the changelog knows it. */
  date: string | null
}

interface Latest {
  release: ReleaseInfo
  /** Whether GitHub said so. */
  confirmed: boolean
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

const keptAt = (newest: string) => `${SITE_URL}/latest-release/${newest}`

/** What an earlier page found, unless Cloudflare's cache has nothing, fails or takes long. */
async function recall(newest: string): Promise<Latest | undefined> {
  const read = async () => (await (await caches.open('release')).match(keptAt(newest)))?.json()
  const late = new Promise<undefined>((resolve) => setTimeout(resolve, 100))
  return Promise.race([read().catch(() => undefined), late])
}

async function keep(newest: string, latest: Latest) {
  const headers = { 'Cache-Control': `max-age=${latest.confirmed ? 300 : 30}` }
  const cache = await caches.open('release')
  await cache.put(keptAt(newest), new Response(JSON.stringify(latest), { headers }))
}

/** A release's files are up within the hour after it's written in the changelog. */
const BUILD_MS = 3 * 60 * 60 * 1000

/**
 * The release to offer: the one GitHub has published or, when GitHub doesn't answer, the
 * changelog's newest that has had time to build.
 */
export async function latestRelease(): Promise<Latest> {
  const releases = getReleases()
  const newest = releases[0].version
  const kept = await recall(newest)
  if (kept) return kept

  const published = await publishedVersion()
  const built = releases.find((r) => r.date && Date.now() - Date.parse(r.date) > BUILD_MS)
  const version = published ?? (built ?? releases[0]).version.replace(/^v/, '')
  const date = releases.find((r) => r.version === `v${version}`)?.date ?? null
  const latest = { release: { version, date }, confirmed: published !== null }

  // While an older one is offered, the newest can come out any minute.
  if (`v${version}` === newest) {
    try {
      waitUntil(keep(newest, latest).catch(() => {}))
    } catch {
      // The next page asks GitHub again.
    }
  }
  return latest
}
