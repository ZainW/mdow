import geistMonoFont from '~/assets/fonts/GeistMono-Variable.woff2?url'
import { createFileRoute, Link } from '@tanstack/react-router'
import { createServerFn } from '@tanstack/react-start'
import { setResponseHeader } from '@tanstack/react-start/server'
import { DownloadButton, PlatformIcon } from '~/components/download-button'
import { assetFor } from '~/components/landing/download-cta'
import { PlatformDownloadRow, type DownloadFormat } from '~/components/platform-download-row'
import { btnPrimary } from '~/lib/button-styles'
import { formatReleaseDate, versionAnchor } from '~/lib/release-format'
import type { PlatformId } from '~/lib/download-links'
import { fetchLatestRelease, type ReleaseInfo } from '~/lib/github-releases'
import { GITHUB_URL, RELEASES_URL } from '~/lib/site'
import { canonical, seo } from '~/lib/seo'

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
    links: [
      canonical('/download'),
      {
        rel: 'preload',
        as: 'font',
        type: 'font/woff2',
        href: geistMonoFont,
        crossOrigin: 'anonymous',
      },
    ],
  }),
  component: DownloadPage,
})

interface PlatformBlock {
  id: PlatformId
  platform: string
  description: string
  formats: DownloadFormat[]
}

function buildPlatforms(release: ReleaseInfo): PlatformBlock[] {
  return [
    {
      id: 'mac',
      platform: 'macOS',
      description: 'Apple Silicon · macOS 15 or newer · unzip and move to Applications',
      formats: release.assets.mac ? [{ label: 'Download .zip', url: release.assets.mac }] : [],
    },
    {
      id: 'windows',
      platform: 'Windows',
      description: 'x64 · Windows 10 or 11 · installs without an administrator',
      formats: release.assets.windows
        ? [{ label: 'Download installer', url: release.assets.windows }]
        : [],
    },
    {
      id: 'linux',
      platform: 'Linux',
      description: 'x64 · Wayland or X11 · a GPU with Vulkan or OpenGL',
      formats: release.assets.appImage
        ? [{ label: 'Download .AppImage', url: release.assets.appImage }]
        : [],
    },
  ]
}

const PRIMARY = [
  { id: 'mac', label: 'macOS', note: 'Apple Silicon · Free and open source' },
  { id: 'windows', label: 'Windows', note: 'Windows 10 or 11, x64 · Free and open source' },
  { id: 'linux', label: 'Linux', note: 'x64 AppImage · Free and open source' },
] as const

function DownloadPage() {
  const { release } = Route.useLoaderData()

  return (
    <div className="mx-auto max-w-4xl px-5 pb-24 pt-14 sm:px-6 md:pt-20">
      <header className="text-center">
        <h1 className="font-display title-page-lg">Get Mdow</h1>
        {release ? (
          <>
            <p className="mt-4 text-muted-foreground">
              Version{' '}
              <span className="font-mono tabular-nums text-foreground">{release.version}</span> ·
              Released {formatReleaseDate(release.publishedAt, 'long')}
              <span className="hidden sm:inline"> · </span>
              <Link
                to="/changelog"
                hash={versionAnchor(`v${release.version}`)}
                className="link-underline relative mx-auto mt-1 block w-fit text-foreground before:absolute before:-inset-x-2 before:-inset-y-2.5 sm:mt-0 sm:inline"
              >
                What&rsquo;s new
              </Link>
            </p>
            {PRIMARY.map(({ id, label, note }) => {
              const href = assetFor(release, id)
              return (
                <div key={id} data-for={id} className="mt-9 flex flex-col items-center gap-3">
                  {href ? (
                    <>
                      <DownloadButton href={href} platform={id} size="lg">
                        Download for {label}
                      </DownloadButton>
                      <p className="text-[13px] text-muted-foreground">{note}</p>
                      {id === 'windows' && (
                        <p className="max-w-sm text-[13px] text-muted-foreground">
                          The installer isn&rsquo;t signed yet, so Windows may warn you: choose More
                          info, then Run anyway.
                        </p>
                      )}
                    </>
                  ) : (
                    <GitHubDownload href={release.htmlUrl} />
                  )}
                </div>
              )
            })}
            <p data-for="mobile" className="mx-auto mt-9 max-w-sm text-lg leading-relaxed">
              Mdow runs on Mac, Windows and Linux. Open this page on your computer to download it.
            </p>
          </>
        ) : (
          <>
            <p className="mx-auto mt-4 max-w-md text-muted-foreground">
              We couldn&rsquo;t load the latest version. You can still get it from GitHub.
            </p>
            <div className="mt-9">
              <GitHubDownload href={RELEASES_URL} />
            </div>
          </>
        )}
      </header>

      {release && (
        <section className="mt-16" aria-labelledby="every-system">
          <h2 id="every-system" className="text-xl font-semibold tracking-[-0.01em]">
            Every system
          </h2>
          <div className="surface-card mt-6 divide-y divide-border-subtle overflow-hidden rounded-2xl">
            {buildPlatforms(release).map((p) => (
              <PlatformDownloadRow
                key={p.id}
                id={p.id}
                icon={<PlatformIcon platform={p.id} className="size-5" />}
                platform={p.platform}
                description={p.description}
                formats={p.formats}
              />
            ))}
          </div>
          <p className="mt-4 text-sm text-muted-foreground">
            Mdow doesn&rsquo;t update itself yet: download the new version when one is out.{' '}
            <Link
              to="/docs/$"
              params={{ _splat: 'installation' }}
              className="link-underline text-foreground"
            >
              Installation guide
            </Link>
          </p>
        </section>
      )}

      <p className="mt-10 text-sm text-muted-foreground">
        Older versions are on{' '}
        <a
          href={RELEASES_URL}
          target="_blank"
          rel="noopener noreferrer"
          className="link-underline text-foreground"
        >
          GitHub Releases
        </a>
        . The source is on{' '}
        <a
          href={GITHUB_URL}
          target="_blank"
          rel="noopener noreferrer"
          className="link-underline text-foreground"
        >
          GitHub
        </a>{' '}
        under the MIT license.
      </p>
    </div>
  )
}

function GitHubDownload({ href }: { href: string }) {
  return (
    <a href={href} className={btnPrimary('lg')}>
      Download from GitHub
    </a>
  )
}
