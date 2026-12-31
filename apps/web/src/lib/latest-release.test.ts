import { afterEach, describe, expect, it, vi } from 'vitest'
import { latestVersion } from './latest-release'

/** Two of these came out within hours of each other. */
const releases = [
  { version: 'v1.16.3', date: '2026-10-23T15:43:32Z' },
  { version: 'v1.16.2', date: '2026-10-23T13:57:54Z' },
  { version: 'v1.16.1', date: '2026-10-20T02:45:26Z' },
]
vi.mock('./changelog', () => ({ getReleases: () => releases }))

function githubAnswers(status: number, location?: string) {
  vi.stubGlobal('fetch', async () => {
    return new Response(null, { status, headers: location ? { location } : {} })
  })
}

const HOUR = 60 * 60 * 1000
function hoursAfterNewest(hours: number) {
  vi.useFakeTimers({ now: Date.parse(releases[0].date) + hours * HOUR, toFake: ['Date'] })
}

afterEach(() => {
  vi.unstubAllGlobals()
  vi.useRealTimers()
})

describe('latestVersion', () => {
  it('offers the version GitHub has published, while a newer one is still building', async () => {
    githubAnswers(302, 'https://github.com/ZainW/mdow/releases/tag/v1.16.2')
    expect(await latestVersion()).toBe('1.16.2')
  })

  it.each([
    ['turns the request away', () => githubAnswers(429)],
    ['redirects somewhere else', () => githubAnswers(302, 'https://github.com/login')],
    [
      'can’t be reached',
      () =>
        vi.stubGlobal('fetch', async () => {
          throw new Error('offline')
        }),
    ],
  ])('still offers the changelog’s newest version when GitHub %s', async (_, github) => {
    hoursAfterNewest(24)
    github()
    expect(await latestVersion()).toBe('1.16.3')
  })

  it('offers the newest that has had time to build when GitHub doesn’t answer', async () => {
    githubAnswers(429)
    hoursAfterNewest(0.25)
    expect(await latestVersion()).toBe('1.16.1')
    hoursAfterNewest(2.9)
    expect(await latestVersion()).toBe('1.16.2')
  })
})
