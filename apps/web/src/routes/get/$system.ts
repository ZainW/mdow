import { createFileRoute } from '@tanstack/react-router'
import { downloadUrl, SYSTEMS } from '~/lib/download-links'
import { latestVersion } from '~/lib/latest-release'

/** Asks GitHub for the version at the click, so that no page has to wait for it. */
export const Route = createFileRoute('/get/$system')({
  server: {
    handlers: {
      GET: async ({ params }) => {
        const system = SYSTEMS.find((s) => s.id === params.system)
        if (!system) return new Response('Not found', { status: 404 })
        return new Response(null, {
          status: 302,
          headers: {
            Location: downloadUrl(await latestVersion(), system.id),
            'Cache-Control': 'no-store',
          },
        })
      },
    },
  },
})
