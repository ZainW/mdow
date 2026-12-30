import { afterEach, describe, expect, it, vi } from 'vitest'
import { getReleases } from '~/lib/changelog'
import { SYSTEMS } from '~/lib/download-links'
import { Route } from '~/routes/get/$system'

const asked = vi.fn<typeof fetch>()

type Handler = (request: { params: { system: string } }) => Promise<Response>
function click(system: string): Promise<Response> {
  vi.stubGlobal('fetch', asked)
  const handlers = Route.options.server?.handlers as unknown as { GET: Handler }
  return handlers.GET({ params: { system } })
}

function githubPublishes(version: string) {
  const location = `https://github.com/ZainW/mdow/releases/tag/v${version}`
  asked.mockResolvedValue(new Response(null, { status: 302, headers: { location } }))
}

afterEach(() => {
  asked.mockReset()
  vi.unstubAllGlobals()
})

describe('/get/$system', () => {
  it.each(SYSTEMS)(
    'leads to the $label file of the version out now, every time',
    async ({ id }) => {
      for (const version of ['2.1.0', '2.2.0']) {
        githubPublishes(version)
        const response = await click(id)
        expect(response.status).toBe(302)
        expect(response.headers.get('Cache-Control')).toBe('no-store')
        const file = new RegExp(
          `^https://github\\.com/ZainW/mdow/releases/download/v${version}/Mdow-${version}-[\\w.-]+$`,
        )
        expect(response.headers.get('Location')).toMatch(file)
      }
    },
  )

  it('leads to a file from the changelog when GitHub can’t be reached', async () => {
    asked.mockRejectedValue(new Error('offline'))
    const location = (await click('linux')).headers.get('Location')
    const files = getReleases().map(({ version }) => {
      const base = 'https://github.com/ZainW/mdow/releases/download'
      return `${base}/${version}/Mdow-${version.slice(1)}-Linux-x64.AppImage`
    })
    expect(files).toContain(location)
  })

  it.each(['beos', '', 'constructor', 'https://example.com', '../linux'])(
    'leads nowhere for %j, and doesn’t ask GitHub',
    async (system) => {
      const response = await click(system)
      expect(response.status).toBe(404)
      expect(response.headers.get('Location')).toBeNull()
      expect(asked).not.toHaveBeenCalled()
    },
  )
})
