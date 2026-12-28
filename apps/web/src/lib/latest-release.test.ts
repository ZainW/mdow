import { afterEach, describe, expect, it, vi } from 'vitest'
import { getReleases } from './changelog'
import { latestRelease } from './latest-release'

const [newest, previous] = getReleases()

function githubAnswers(status: number, location?: string) {
  vi.stubGlobal('fetch', async () => {
    return new Response(null, { status, headers: location ? { location } : {} })
  })
}

const HOUR = 60 * 60 * 1000
function hoursAfterNewest(hours: number) {
  vi.useFakeTimers({ now: Date.parse(newest.date!) + hours * HOUR, toFake: ['Date'] })
}

afterEach(() => {
  vi.unstubAllGlobals()
  vi.useRealTimers()
})

describe('latestRelease', () => {
  it('offers the version GitHub has published, while a newer one is still building', async () => {
    githubAnswers(302, `https://github.com/ZainW/mdow/releases/tag/${previous.version}`)
    expect(await latestRelease()).toEqual({
      release: { version: previous.version.slice(1), date: previous.date },
      confirmed: true,
    })
  })

  it('has no date for a version the changelog doesn’t list', async () => {
    githubAnswers(302, 'https://github.com/ZainW/mdow/releases/tag/v99.0.0')
    expect((await latestRelease()).release).toEqual({ version: '99.0.0', date: null })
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
    expect(await latestRelease()).toEqual({
      release: { version: newest.version.slice(1), date: newest.date },
      confirmed: false,
    })
  })
  it('offers the version before when GitHub doesn’t answer and the newest may still be building', async () => {
    hoursAfterNewest(0.25)
    githubAnswers(429)
    expect((await latestRelease()).release.version).toBe(previous.version.slice(1))
  })
})
