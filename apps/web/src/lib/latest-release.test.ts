import { waitUntil } from 'cloudflare:workers'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ChangelogRelease } from './changelog'
import { latestRelease } from './latest-release'

const MINUTE = 60 * 1000
const HOUR = 60 * MINUTE

/** The changelog. Its newest release came out an hour after the one before. */
const listed = [
  { version: 'v1.10.0', date: '2026-10-23T15:00:00.000Z' },
  { version: 'v1.9.1', date: '2026-10-23T14:00:00.000Z' },
  { version: 'v1.9.0', date: '2026-09-01T12:00:00.000Z' },
]
let changelog = listed
vi.mock('./changelog', () => ({ getReleases: () => changelog as ChangelogRelease[] }))

const NEWEST = { release: { version: '1.10.0', date: listed[0].date }, confirmed: true }
const PREVIOUS = { release: { version: '1.9.1', date: listed[1].date }, confirmed: true }

const asked = vi.fn<typeof fetch>()

function githubAnswers(status: number, location?: string) {
  asked.mockImplementation(
    async () => new Response(null, { status, headers: location ? { location } : {} }),
  )
}

const publishes = (version: string) =>
  githubAnswers(302, `https://github.com/ZainW/mdow/releases/tag/v${version}`)

const pass = (ms: number) => vi.advanceTimersByTimeAsync(ms)
const hoursAfterNewest = (hours: number) =>
  vi.setSystemTime(Date.parse(listed[0].date) + hours * HOUR)

/** Cloudflare's cache, which doesn't hand out what has expired. */
function workingCache() {
  const kept = new Map<string, { body: string; until: number }>()
  return {
    match: async (key: string): Promise<Response | undefined> => {
      const entry = kept.get(key)
      return entry && Date.now() < entry.until ? new Response(entry.body) : undefined
    },
    put: async (key: string, response: Response) => {
      const seconds = Number(response.headers.get('Cache-Control')?.match(/max-age=(\d+)/)?.[1])
      kept.set(key, { body: await response.text(), until: Date.now() + seconds * 1000 })
    },
  }
}
const useCache = (cache: object) => vi.stubGlobal('caches', { open: async () => cache })

beforeEach(() => {
  vi.useFakeTimers()
  hoursAfterNewest(24)
  changelog = listed
  asked.mockReset()
  publishes('1.10.0')
  vi.stubGlobal('fetch', asked)
  useCache(workingCache())
})

afterEach(() => {
  vi.mocked(waitUntil).mockReset()
  vi.unstubAllGlobals()
  vi.useRealTimers()
})

describe('latestRelease', () => {
  it('offers the version GitHub has published, while a newer one is still building', async () => {
    publishes('1.9.1')
    expect(await latestRelease()).toEqual(PREVIOUS)
  })

  it('has no date for a version the changelog doesn’t list', async () => {
    publishes('99.0.0')
    expect((await latestRelease()).release).toEqual({ version: '99.0.0', date: null })
  })

  it.each([
    ['turns the request away', () => githubAnswers(429)],
    ['redirects somewhere else', () => githubAnswers(302, 'https://github.com/login')],
    ['can’t be reached', () => asked.mockRejectedValue(new Error('offline'))],
  ])('still offers the changelog’s newest version when GitHub %s', async (_, github) => {
    github()
    expect(await latestRelease()).toEqual({ ...NEWEST, confirmed: false })
  })

  it('offers the version before when GitHub doesn’t answer and the newest may still be building', async () => {
    hoursAfterNewest(2.5)
    githubAnswers(429)
    expect(await latestRelease()).toEqual({ ...PREVIOUS, confirmed: false })
  })

  it('asks GitHub about the newest once in five minutes', async () => {
    for (let i = 0; i < 5; i++) {
      expect(await latestRelease()).toEqual(NEWEST)
      await pass(MINUTE - 1)
    }
    expect(asked).toHaveBeenCalledTimes(1)
    await pass(MINUTE)
    await latestRelease()
    expect(asked).toHaveBeenCalledTimes(2)
  })

  it('asks a GitHub that doesn’t answer once in half a minute', async () => {
    githubAnswers(429)
    for (let i = 0; i < 3; i++) {
      expect((await latestRelease()).confirmed).toBe(false)
      await pass(1)
    }
    expect(asked).toHaveBeenCalledTimes(1)
    await pass(MINUTE / 2)
    publishes('1.10.0')
    expect(await latestRelease()).toEqual(NEWEST)
  })

  it.each(['1.9.1', '1.11.0'])('asks for every page while GitHub offers %s', async (version) => {
    publishes(version)
    for (let i = 0; i < 3; i++) expect((await latestRelease()).release.version).toBe(version)
    expect(asked).toHaveBeenCalledTimes(3)
    publishes('1.10.0')
    expect(await latestRelease()).toEqual(NEWEST)
  })

  it('asks again once the changelog has a newer release', async () => {
    await latestRelease()
    changelog = [{ version: 'v1.11.0', date: new Date().toISOString() }, ...listed]
    publishes('1.11.0')
    expect((await latestRelease()).release.version).toBe('1.11.0')
  })

  it('offers a release that’s withdrawn for five minutes at most', async () => {
    await latestRelease()
    publishes('1.9.1')
    await pass(5 * MINUTE)
    expect(await latestRelease()).toEqual(PREVIOUS)
  })

  const never = () => new Promise<never>(() => {})
  const fails = async () => {
    throw new Error('no cache')
  }
  it.each<[string, () => void]>([
    ['there’s no cache', () => vi.stubGlobal('caches', undefined)],
    ['the cache can’t be opened', () => vi.stubGlobal('caches', { open: fails })],
    ['reading fails', () => useCache({ ...workingCache(), match: fails })],
    ['reading never ends', () => useCache({ ...workingCache(), match: never })],
    ['writing fails', () => useCache({ ...workingCache(), put: fails })],
    ['writing never ends', () => useCache({ ...workingCache(), put: never })],
    [
      'nothing can run after the response',
      () => {
        useCache({ ...workingCache(), put: never })
        vi.mocked(waitUntil).mockImplementation(() => {
          throw new Error('no waitUntil')
        })
      },
    ],
  ])('asks GitHub for every page when %s', async (_, breaks) => {
    breaks()
    for (const version of ['1.10.0', '1.9.1', '1.10.0']) {
      publishes(version)
      const page = latestRelease()
      await pass(100)
      const answer = await Promise.race([page, Promise.resolve('still waiting')])
      expect(answer).toEqual(version === '1.10.0' ? NEWEST : PREVIOUS)
    }
    expect(asked).toHaveBeenCalledTimes(3)
  })
})
