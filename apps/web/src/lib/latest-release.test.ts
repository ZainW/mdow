import { waitUntil } from 'cloudflare:workers'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { getReleases } from './changelog'
import { latestRelease } from './latest-release'

const [newest, previous] = getReleases()
const NEWEST = newest.version.slice(1)
const PREVIOUS = previous.version.slice(1)

const MINUTE = 60 * 1000
const HOUR = 60 * MINUTE

const tag = (version: string) => `https://github.com/ZainW/mdow/releases/tag/v${version}`

/** What GitHub answers with, and after how long. */
let github: { ms: number; status: number; location?: string }
const asked = vi.fn<typeof fetch>()

function publishes(version: string, ms = 70) {
  github = { ms, status: 302, location: tag(version) }
}

const hangs = () => (github = { ms: Infinity, status: 200 })

/** One data center's cache, which doesn't hand out what has expired. */
function dataCenter() {
  const kept = new Map<string, { body: string; until: number }>()
  return {
    open: async () => ({
      match: async (key: string) => {
        const entry = kept.get(key)
        return entry && Date.now() < entry.until ? new Response(entry.body) : undefined
      },
      put: async (key: string, response: Response) => {
        const seconds = Number(response.headers.get('Cache-Control')?.match(/max-age=(\d+)/)?.[1])
        kept.set(key, { body: await response.text(), until: Date.now() + seconds * 1000 })
      },
    }),
  }
}

/** A page view: what it offers and how long it waited for that. */
async function view() {
  const start = Date.now()
  let waited = 0
  const page = latestRelease().then((result) => {
    waited = Date.now() - start
    return result
  })
  // In small steps, so that the time read when the page is ready is when it was.
  for (let ms = 0; ms < 3000; ms += 10) await vi.advanceTimersByTimeAsync(10)
  const { release, maxAge } = await page
  await Promise.allSettled(vi.mocked(waitUntil).mock.calls.flat())
  return { version: release.version, date: release.date, maxAge, waited }
}

const pass = (ms: number) => vi.setSystemTime(Date.now() + ms)
const hoursAfterNewest = (hours: number) =>
  vi.setSystemTime(Date.parse(newest.date!) + hours * HOUR)

beforeEach(() => {
  vi.useFakeTimers()
  hoursAfterNewest(24)
  publishes(NEWEST)
  asked.mockReset().mockImplementation(
    (_, init) =>
      new Promise((resolve, reject) => {
        const { ms, status, location } = github
        init!.signal!.addEventListener('abort', () => reject(new Error('timed out')))
        if (ms === Infinity) return
        const headers: HeadersInit = location ? { location } : {}
        setTimeout(() => resolve(new Response(null, { status, headers })), ms)
      }),
  )
  vi.mocked(waitUntil).mockClear()
  vi.stubGlobal('fetch', asked)
  vi.stubGlobal('caches', dataCenter())
  vi.spyOn(AbortSignal, 'timeout').mockImplementation((ms) => {
    const controller = new AbortController()
    setTimeout(() => controller.abort(), ms)
    return controller.signal
  })
})

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
  vi.useRealTimers()
})

describe('latestRelease', () => {
  it('offers the version GitHub has published, while a newer one is still building', async () => {
    hoursAfterNewest(0.25)
    publishes(PREVIOUS)
    expect(await view()).toMatchObject({ version: PREVIOUS, date: previous.date })
  })

  it('has no date for a version the changelog doesn’t list', async () => {
    publishes('99.0.0')
    expect(await view()).toMatchObject({ version: '99.0.0', date: null })
  })

  it.each([
    ['turns the request away', () => (github = { ms: 70, status: 429 })],
    ['answers with a page', () => (github = { ms: 70, status: 200 })],
    [
      'redirects somewhere else',
      () => (github = { ms: 70, status: 302, location: 'https://github.com/login' }),
    ],
    ['hangs', hangs],
    ['can’t be reached', () => asked.mockRejectedValue(new Error('offline'))],
  ])('offers the changelog’s newest version when GitHub %s', async (_, fails) => {
    fails()
    expect(await view()).toMatchObject({ version: NEWEST, date: newest.date, maxAge: 30 })
  })

  it('offers the version before when GitHub doesn’t answer and the newest may still be building', async () => {
    hoursAfterNewest(0.25)
    hangs()
    expect((await view()).version).toBe(PREVIOUS)
  })

  it('asks GitHub once for all the views in five minutes', async () => {
    publishes(NEWEST, 400)
    const first = await view()
    expect(first.waited).toBeGreaterThanOrEqual(400)
    for (let i = 0; i < 20; i++) expect((await view()).waited).toBe(0)
    expect(asked).toHaveBeenCalledTimes(1)
  })

  it('asks again behind the page, which doesn’t wait for it', async () => {
    await view()
    pass(6 * MINUTE)
    publishes(NEWEST, 400)
    expect((await view()).waited).toBe(0)
    expect(asked).toHaveBeenCalledTimes(2)
    await view()
    expect(asked).toHaveBeenCalledTimes(2)
  })

  it('waits half a second at most, and not again in the next minute', async () => {
    hangs()
    expect((await view()).waited).toBeLessThanOrEqual(510)
    for (let i = 0; i < 10; i++) expect((await view()).waited).toBe(0)
    expect(asked).toHaveBeenCalledTimes(1)
    pass(MINUTE)
    publishes(NEWEST)
    expect((await view()).maxAge).toBeGreaterThan(30)
    expect(asked).toHaveBeenCalledTimes(2)
  })

  it('keeps an answer that came too late for the page that asked', async () => {
    hoursAfterNewest(1)
    publishes(NEWEST, 1500)
    expect((await view()).version).toBe(PREVIOUS)
    expect(await view()).toMatchObject({ version: NEWEST, waited: 0 })
    expect(asked).toHaveBeenCalledTimes(1)
  })

  it('shows a release within ten minutes, the time in a browser’s cache included', async () => {
    hoursAfterNewest(0.5)
    publishes(PREVIOUS)
    await view()
    publishes(NEWEST)
    const out = Date.now()
    let latest = 0
    for (let minute = 0; minute < 12; minute++) {
      const { version, maxAge } = await view()
      if (version === PREVIOUS) latest = Date.now() + maxAge * 1000 - out
      pass(MINUTE)
    }
    expect(latest).toBeGreaterThan(0)
    expect(latest).toBeLessThanOrEqual(10 * MINUTE)
  })

  it('doesn’t offer an old answer once a newer release is in the changelog', async () => {
    hoursAfterNewest(0)
    publishes(PREVIOUS)
    await view()
    pass(2 * HOUR)
    publishes(NEWEST)
    expect((await view()).version).toBe(NEWEST)
  })

  it('serves the newest at once, however long ago GitHub said so', async () => {
    await view()
    pass(48 * HOUR)
    hangs()
    expect(await view()).toMatchObject({ version: NEWEST, waited: 0, maxAge: 30 })
  })

  it('doesn’t go back to the version before when GitHub stops answering', async () => {
    hoursAfterNewest(0.5)
    await view()
    github = { ms: 70, status: 429 }
    for (let i = 0; i < 6; i++) {
      pass(20 * MINUTE)
      expect((await view()).version).toBe(NEWEST)
    }
  })

  it('doesn’t offer a release GitHub said isn’t out, when it then stops answering', async () => {
    hoursAfterNewest(4)
    publishes(PREVIOUS)
    await view()
    hangs()
    pass(20 * MINUTE)
    expect((await view()).version).toBe(PREVIOUS)
  })

  it('keeps the later answer when an earlier one comes in after it', async () => {
    hoursAfterNewest(0.5)
    publishes(PREVIOUS, 1800)
    const slow = latestRelease()
    await vi.advanceTimersByTimeAsync(100)
    publishes(NEWEST, 70)
    expect((await view()).version).toBe(NEWEST)
    await slow
    expect((await view()).version).toBe(NEWEST)
  })

  it('still answers where there’s no cache', async () => {
    vi.stubGlobal('caches', undefined)
    expect((await view()).version).toBe(NEWEST)
  })
})
