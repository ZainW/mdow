import { waitUntil } from 'cloudflare:workers'
import { getReleases, type ChangelogRelease } from './changelog'
import { SITE_URL } from './seo'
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

/** What GitHub last said, if it has. */
interface Known {
  version: string | null
  /** When it was asked. */
  at: number
  askAgainAt: number
}

const MINUTE = 60 * 1000
/** How long a release can take to show, counting the time a browser keeps the page. */
const SHOWS_WITHIN = 10 * MINUTE
const ASK_EVERY = 5 * MINUTE
/** After GitHub didn't answer. */
const RETRY_EVERY = MINUTE
/** The longest a page waits for GitHub. */
const WAIT_MS = 500

const KEY = `${SITE_URL}/latest-release`

const NOTHING: Known = { version: null, at: 0, askAgainAt: 0 }

/** Cloudflare keeps this in each data center, so it outlives the Worker's memory. */
async function recall(): Promise<Known> {
  try {
    const kept = await (await caches.open('release')).match(KEY)
    return kept ? await kept.json() : NOTHING
  } catch {
    return NOTHING
  }
}

async function remember(known: Known) {
  // A slow answer can come in after one that was asked for later.
  if ((await recall()).at > known.at) return
  const headers = { 'Cache-Control': 'max-age=604800' }
  await (await caches.open('release')).put(KEY, new Response(JSON.stringify(known), { headers }))
}

async function ask(before: Known): Promise<Known> {
  const at = Date.now()
  const version = await publishedVersion()
  return version
    ? { version, at, askAgainAt: at + ASK_EVERY }
    : { ...before, askAgainAt: Date.now() + RETRY_EVERY }
}

/** A release's files are up within the hour after it's written in the changelog. */
const BUILD_MS = 3 * 60 * MINUTE

function builtAt(release: ChangelogRelease): number {
  return release.date ? Date.parse(release.date) + BUILD_MS : Infinity
}

function isOlder(version: string, than: string): boolean {
  return version.localeCompare(than, 'en', { numeric: true }) < 0
}

function isFresh(known: Known): boolean {
  return known.version !== null && Date.now() - known.at < SHOWS_WITHIN
}

/**
 * The release to offer, and for how many seconds a browser may keep it: the one GitHub has
 * published or, when GitHub hasn't said, the changelog's newest that has had time to build.
 */
export async function latestRelease(): Promise<{ release: ReleaseInfo; maxAge: number }> {
  const releases = getReleases()
  let known = await recall()

  if (Date.now() >= known.askAgainAt) {
    const asking = ask(known)
    waitUntil(asking.then(remember))
    // A release is in the changelog before it's built, so nothing newer than its newest is out.
    const isNewest = `v${known.version}` === releases[0].version
    if (!isFresh(known) && !isNewest) {
      const waited = new Promise<Known>((resolve) => setTimeout(resolve, WAIT_MS, known))
      known = await Promise.race([asking, waited])
    }
  }

  const built = releases.find((r) => Date.now() > builtAt(r)) ?? releases[0]
  let version = built.version.replace(/^v/, '')
  // What GitHub said stands until a newer release has had time to build.
  if (
    known.version &&
    (isFresh(known) || known.at > builtAt(built) || !isOlder(known.version, version))
  ) {
    version = known.version
  }
  const date = releases.find((r) => r.version === `v${version}`)?.date ?? null
  const maxAge = isFresh(known) ? Math.ceil((known.at + SHOWS_WITHIN - Date.now()) / 1000) : 30
  return { release: { version, date }, maxAge }
}
