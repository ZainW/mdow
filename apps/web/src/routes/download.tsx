import { createFileRoute, Link } from '@tanstack/react-router'
import { createServerFn } from '@tanstack/react-start'
import { setResponseHeader } from '@tanstack/react-start/server'
import { downloadUrl, SYSTEMS, type PlatformId } from '~/lib/download-links'
import { latestRelease } from '~/lib/latest-release'
import { formatReleaseDate, versionAnchor } from '~/lib/release-format'
import { canonical, seo } from '~/lib/seo'
import { GITHUB_URL, RELEASES_URL } from '~/lib/site'

const loadDownloadData = createServerFn({ method: 'GET' }).handler(async () => {
  const { release, confirmed } = await latestRelease()

  setResponseHeader(
    'Cache-Control',
    confirmed ? 'public, max-age=600, s-maxage=600' : 'public, max-age=30, s-maxage=30',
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

const FORMAT: Record<PlatformId, string> = {
  mac: 'Download .zip',
  windows: 'Download .exe',
  linux: 'Download .AppImage',
}

function DownloadPage() {
  const { release } = Route.useLoaderData()

  return (
    <div className="wrap get">
      <h1>Download Mdow</h1>
      <p className="get-version">
        Version {release.version}
        {release.date && `, ${formatReleaseDate(release.date, 'long')}`}.{' '}
        <Link to="/changelog" hash={versionAnchor(`v${release.version}`)}>
          What’s new
        </Link>
      </p>
      <div className="get-yours">
        {SYSTEMS.map((s) => (
          <div key={s.id} data-for={s.id}>
            <a href={downloadUrl(release.version, s.id)} className="button">
              Download for {s.label}
            </a>
            <p>
              For {s.needs}. {HOW[s.id]}
            </p>
          </div>
        ))}
        <p data-for="mobile">
          Mdow runs on Mac, Windows and Linux. Open this page on your computer to download it.
        </p>
      </div>
      <h2>Every system</h2>
      <ul>
        {SYSTEMS.map((s) => (
          <li key={s.id}>
            <a href={downloadUrl(release.version, s.id)}>
              <strong>{s.label}</strong> <span>{s.needs}</span> <span>{FORMAT[s.id]}</span>
            </a>
          </li>
        ))}
      </ul>
      <p className="get-notes">
        Free and open source. Mdow doesn’t update itself yet, so come back here for the next one.
        There’s an{' '}
        <Link to="/docs/$" params={{ _splat: 'installation' }}>
          installation guide
        </Link>
        , <a href={RELEASES_URL}>older versions</a> and the <a href={GITHUB_URL}>source</a>, under
        the MIT license.
      </p>
    </div>
  )
}
