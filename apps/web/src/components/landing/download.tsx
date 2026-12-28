import { Link } from '@tanstack/react-router'
import { downloadUrl, SYSTEMS } from '~/lib/download-links'
import type { ReleaseInfo } from '~/lib/latest-release'

/** The visitor's own download. CSS shows the one for their system. */
export function Download({ release }: { release: ReleaseInfo }) {
  return (
    <>
      {SYSTEMS.map(({ id, label }) => (
        <a key={id} data-for={id} href={downloadUrl(release.version, id)} className="button">
          Download for {label}
        </a>
      ))}
      <Link data-for="mobile" to="/download" className="button">
        Get it for your computer
      </Link>
    </>
  )
}
