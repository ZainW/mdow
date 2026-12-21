import { Link } from '@tanstack/react-router'
import { DownloadButton } from '~/components/download-button'
import { btnPrimary } from '~/lib/button-styles'
import type { PlatformId } from '~/lib/download-links'
import type { ReleaseInfo } from '~/lib/github-releases'

/** The release asset for a system: the Mac zip, or the AppImage on Linux. */
function assetFor(release: ReleaseInfo | null, platform: PlatformId): string | null {
  if (!release) return null
  return platform === 'mac' ? release.assets.mac : release.assets.appImage
}

const PLATFORMS = [
  { id: 'mac', label: 'macOS' },
  { id: 'linux', label: 'Linux' },
] as const

/**
 * The primary download for the visitor's system, falling back to the download page when the
 * release has no build for it. Every variant is rendered and `data-for` shows one.
 */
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
        Get Mdow for Mac or Linux
      </Link>
    </>
  )
}

/** "Also on Linux" on a Mac, and the other way round. Phones already have both named above it. */
export function OtherPlatformNote() {
  const link =
    'link-underline relative before:absolute before:-inset-x-2 before:-inset-y-3 active:text-foreground'
  return (
    <>
      <span data-for="mac">
        {' · '}
        <Link to="/download" className={link}>
          Also on Linux
        </Link>
      </span>
      <span data-for="linux">
        {' · '}
        <Link to="/download" className={link}>
          Also on macOS
        </Link>
      </span>
    </>
  )
}
