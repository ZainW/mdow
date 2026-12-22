import { useEffect, useState } from 'react'
import { createFileRoute, Link } from '@tanstack/react-router'
import { createServerFn } from '@tanstack/react-start'
import { setResponseHeader } from '@tanstack/react-start/server'
import { assetFor, SYSTEMS, type PlatformId } from '~/lib/download-links'
import { fetchLatestRelease } from '~/lib/github-releases'
import { formatReleaseDate, versionAnchor } from '~/lib/release-format'
import { canonical, seo } from '~/lib/seo'
import { GITHUB_URL, RELEASES_URL } from '~/lib/site'

const loadDownloadData = createServerFn({ method: 'GET' }).handler(async () => {
  const release = await fetchLatestRelease()

  setResponseHeader(
    'Cache-Control',
    release ? 'public, max-age=600, s-maxage=600' : 'public, max-age=30, s-maxage=30',
  )

  return { release }
})

export const Route = createFileRoute('/download')({
  loader: () => loadDownloadData(),
  head: () => ({
    meta: seo({
      title: 'Download Mdow for Mac, Windows and Linux',
      description:
        'Download Mdow for Apple Silicon Macs, Windows or x64 Linux. One native app on all three, free and open source.',
      path: '/download',
    }),
    links: [canonical('/download')],
  }),
  component: DownloadPage,
})

const HOW: Record<PlatformId, string> = {
  mac: 'Unzip it and move Mdow to Applications. It’s signed and notarized.',
  windows:
    'It installs without an administrator. It isn’t signed yet, so Windows may warn you: choose More info, then Run anyway.',
  linux: 'It’s an AppImage. Make it executable, then run it.',
}

const REASONS = ['I want to', 'I have to', 'I was cc’d', 'I already said “looks good”']

function DownloadPage() {
  const { release } = Route.useLoaderData()
  const [system, setSystem] = useState<PlatformId | null>(null)
  const [issued, setIssued] = useState(false)

  // CSS ticks the visitor's system from the first paint. This makes it a real choice.
  useEffect(() => {
    const { platform } = document.documentElement.dataset
    if (platform !== 'mobile') setSystem(SYSTEMS.find((s) => s.id === platform)?.id ?? 'mac')
  }, [])

  return (
    <div className="requisition-page">
      <div className="requisition">
        <header>
          <h1>Request to read a document</h1>
          <p>
            {release && (
              <>
                <Link to="/changelog" hash={versionAnchor(`v${release.version}`)}>
                  Form MD-{release.version}
                </Link>
                <br />
                {formatReleaseDate(release.publishedAt)}
                <br />
              </>
            )}
            Fee: none
          </p>
        </header>
        <fieldset data-untouched={system ? undefined : ''}>
          <legend>1. Your computer</legend>
          {SYSTEMS.map((s) => (
            <label key={s.id}>
              <input
                type="radio"
                name="system"
                value={s.id}
                checked={system === s.id}
                onChange={() => {
                  setSystem(s.id)
                  setIssued(false)
                }}
              />
              <span>
                <strong>{s.label}</strong> {s.needs}
              </span>
            </label>
          ))}
        </fieldset>
        <fieldset>
          <legend>2. Reason for reading</legend>
          {REASONS.map((reason, i) => (
            <label key={reason}>
              <input type="checkbox" defaultChecked={i === REASONS.length - 1} />
              <span>{reason}</span>
            </label>
          ))}
        </fieldset>
        <div className="requisition-blank">
          <p>3. Name, email address, company size</p>
          <p>This section intentionally left blank.</p>
          <span className="stamp" data-down={issued ? '' : undefined} aria-hidden>
            Issued
          </span>
        </div>
        <footer>
          {SYSTEMS.map((s) => (
            <div
              key={s.id}
              data-for={system ? undefined : s.id}
              hidden={!!system && system !== s.id}
            >
              <a
                href={assetFor(release, s.id) ?? RELEASES_URL}
                className="button"
                onClick={() => setIssued(true)}
              >
                Download for {s.label}
              </a>
              <p>{HOW[s.id]}</p>
            </div>
          ))}
          {!system && (
            <p data-for="mobile">
              Mdow runs on Mac, Windows and Linux. Open this page on your computer to download it.
            </p>
          )}
        </footer>
      </div>
      <p className="requisition-notes">
        Mdow doesn’t update itself yet, so come back here for the next one. There’s an{' '}
        <Link to="/docs/$" params={{ _splat: 'installation' }}>
          installation guide
        </Link>
        , <a href={RELEASES_URL}>older versions</a> and the <a href={GITHUB_URL}>source</a>, under
        the MIT license.
      </p>
    </div>
  )
}
