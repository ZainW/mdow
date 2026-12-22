import { Link } from '@tanstack/react-router'
import { assetFor, SYSTEMS } from '~/lib/download-links'
import type { ReleaseInfo } from '~/lib/github-releases'

/** The visitor's own download. CSS shows the one for their system. */
export function Download({ release }: { release: ReleaseInfo | null }) {
  return (
    <>
      {SYSTEMS.map(({ id, label }) => {
        const href = assetFor(release, id)
        return href ? (
          <a key={id} data-for={id} href={href} className="button">
            Download for {label}
          </a>
        ) : (
          <Link key={id} data-for={id} to="/download" className="button">
            Download for {label}
          </Link>
        )
      })}
      <Link data-for="mobile" to="/download" className="button">
        Get it for your computer
      </Link>
    </>
  )
}
