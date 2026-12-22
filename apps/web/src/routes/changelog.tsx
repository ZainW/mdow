import { useEffect, type CSSProperties } from 'react'
import { createFileRoute, Link, useLocation } from '@tanstack/react-router'
import { createServerFn } from '@tanstack/react-start'
import { getReleases, releaseHeadline } from '~/lib/changelog'
import { formatReleaseDate } from '~/lib/release-format'
import { RELEASES_URL } from '~/lib/site'
import { canonical, seo } from '~/lib/seo'

const fetchChangelog = createServerFn({ method: 'GET' }).handler(async () => {
  const { renderToHtml, init } = await import('md4x')
  await init()
  return getReleases().map((release) => ({
    version: release.version,
    anchor: release.anchor,
    date: release.date,
    headline: releaseHeadline(release, 90),
    html: renderToHtml(release.markdown),
  }))
})

export const Route = createFileRoute('/changelog')({
  loader: () => fetchChangelog(),
  head: () => ({
    meta: seo({
      title: 'Changelog — Mdow',
      description: 'What changed in each version of Mdow, newest first.',
      path: '/changelog',
    }),
    links: [canonical('/changelog')],
  }),
  component: ChangelogPage,
})

/** How far each memo lies from straight, in degrees. */
const TILT = [-0.5, 0.7, -0.9, 0.4]

function ChangelogPage() {
  const releases = Route.useLoaderData()
  const hash = useLocation({ select: (l) => l.hash })

  // The feed and the home page link to single releases, which start out folded.
  useEffect(() => {
    const memo = hash && document.getElementById(hash)
    const details = memo && memo.querySelector('details')
    if (!details) return
    details.open = true
    memo.scrollIntoView()
  }, [hash])

  return (
    <div className="wrap releases">
      <h1>Changelog</h1>
      <p>
        Every release, as a memo. You’re only behind on the ones you haven’t opened. To catch up,{' '}
        <Link to="/download">download the latest</Link>.
      </p>
      <p className="releases-links">
        <a href="/changelog/rss.xml">Subscribe by RSS</a>
        <a href={RELEASES_URL}>Releases on GitHub</a>
      </p>
      <ol>
        {releases.map((release, i) => (
          <li
            key={release.version}
            id={release.anchor}
            style={{ '--tilt': `${TILT[i % TILT.length]}deg` } as CSSProperties}
          >
            <details open={i === 0}>
              <summary>
                <h2>{release.version}</h2>
                <span>{release.headline}</span>
                {release.date && (
                  <time dateTime={release.date}>{formatReleaseDate(release.date)}</time>
                )}
              </summary>
              {/* Trusted: rendered server-side from our own changelog.md by md4x. */}
              <div
                className="prose max-w-[53rem]"
                dangerouslySetInnerHTML={{ __html: release.html }}
              />
              <a href={`#${release.anchor}`} className="releases-permalink">
                Link to {release.version}
              </a>
            </details>
          </li>
        ))}
      </ol>
    </div>
  )
}
