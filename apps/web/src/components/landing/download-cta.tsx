import { Link } from '@tanstack/react-router'
import { DownloadButton } from '~/components/download-button'
import { btnPrimary } from '~/lib/button-styles'
import type { PlatformId } from '~/lib/download-links'
import type { ReleaseInfo } from '~/lib/github-releases'

const ASSETS = { mac: 'mac', windows: 'windows', linux: 'appImage' } as const

/** The release's download for a system. */
export function assetFor(release: ReleaseInfo | null, platform: PlatformId): string | null {
  return release?.assets[ASSETS[platform]] ?? null
}

const PLATFORMS = [
  { id: 'mac', label: 'macOS' },
  { id: 'windows', label: 'Windows' },
  { id: 'linux', label: 'Linux' },
] as const

export function DownloadCta({
  release,
  className,
}: {
  release: ReleaseInfo | null
  className?: string
}) {
  return (
    <>
      {PLATFORMS.map(({ id, label }) => {
        const href = assetFor(release, id)
        return href ? (
          <DownloadButton
            key={id}
            data-for={id}
            href={href}
            platform={id}
            size="lg"
            className={className}
          >
            Download for {label}
          </DownloadButton>
        ) : (
          <Link key={id} data-for={id} to="/download" className={btnPrimary('lg', className)}>
            Download for free
          </Link>
        )
      })}
      <Link data-for="mobile" to="/download" className={btnPrimary('lg', className)}>
        Get Mdow for your computer
      </Link>
    </>
  )
}

export function OtherPlatformNote() {
  const link =
    'link-underline relative before:absolute before:-inset-x-2 before:-inset-y-3 active:text-foreground'
  return (
    <>
      <span data-for="mac">
        {' · '}
        <Link to="/download" className={link}>
          Also on Windows and Linux
        </Link>
      </span>
      <span data-for="windows">
        {' · '}
        <Link to="/download" className={link}>
          Also on macOS and Linux
        </Link>
      </span>
      <span data-for="linux">
        {' · '}
        <Link to="/download" className={link}>
          Also on macOS and Windows
        </Link>
      </span>
    </>
  )
}
