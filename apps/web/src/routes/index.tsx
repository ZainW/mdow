import { createFileRoute } from '@tanstack/react-router'
import { createServerFn } from '@tanstack/react-start'
import { setResponseHeader } from '@tanstack/react-start/server'
import { Ask } from '~/components/landing/ask'
import { ClearDesk } from '~/components/landing/clear-desk'
import { Depth } from '~/components/landing/depth'
import { Hero } from '~/components/landing/hero'
import { Memo } from '~/components/landing/memo'
import { Receipt } from '~/components/landing/receipt'
import { Ways } from '~/components/landing/ways'
import { getReleases } from '~/lib/changelog'
import { latestRelease } from '~/lib/latest-release'
import {
  absoluteUrl,
  canonical,
  jsonLd,
  seo,
  SITE_DESCRIPTION,
  SITE_TITLE,
  SITE_URL,
} from '~/lib/seo'

const loadHomeData = createServerFn({ method: 'GET' }).handler(async () => {
  const { release, confirmed } = await latestRelease()

  setResponseHeader(
    'Cache-Control',
    confirmed ? 'public, max-age=600, s-maxage=600' : 'public, max-age=30, s-maxage=30',
  )

  return { release, version: getReleases()[0]?.version }
})

export const Route = createFileRoute('/')({
  loader: () => loadHomeData(),
  head: ({ loaderData }) => ({
    meta: seo({
      title: SITE_TITLE,
      description: SITE_DESCRIPTION,
    }),
    links: [canonical('/')],
    scripts: [
      {
        type: 'application/ld+json',
        children: jsonLd({
          '@context': 'https://schema.org',
          '@type': 'SoftwareApplication',
          name: 'Mdow',
          url: SITE_URL,
          image: absoluteUrl('/og-image.png'),
          description:
            'A native, GPU-rendered markdown reader for macOS, Windows and Linux, with a companion that runs Claude Code, Codex, Cursor or OpenCode.',
          applicationCategory: 'UtilitiesApplication',
          operatingSystem: 'macOS, Windows, Linux',
          softwareVersion: loaderData?.release.version,
          downloadUrl: absoluteUrl('/download'),
          isAccessibleForFree: true,
          license: 'https://opensource.org/license/mit',
          offers: {
            '@type': 'Offer',
            price: '0',
            priceCurrency: 'USD',
          },
          featureList: [
            'A companion that runs Claude Code, Codex, Cursor or OpenCode',
            'Answers that list their sources, and edits you review',
            'GPU-rendered markdown, and local HTML files',
            'Mermaid diagrams and LaTeX math',
            'Syntax highlighting for about 80 languages',
            'Omarchy theme support',
            'Folder browsing and document outlines',
          ],
          sameAs: ['https://github.com/ZainW/mdow'],
          author: {
            '@type': 'Person',
            name: 'Zain Wania',
            url: 'https://zainwania.dev',
          },
        }),
      },
    ],
  }),
  component: HomePage,
})

function HomePage() {
  const { release, version } = Route.useLoaderData()

  return (
    <>
      <Hero release={release} />
      <Memo />
      <Depth />
      <Ways />
      <Ask />
      <Receipt version={version} />
      <ClearDesk release={release} />
    </>
  )
}
