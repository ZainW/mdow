import { Link } from '@tanstack/react-router'
import { SYSTEMS } from '~/lib/download-links'

/** The visitor's own download. CSS shows the one for their system. */
export function Download() {
  return (
    <>
      {SYSTEMS.map(({ id, label }) => (
        <a key={id} data-for={id} href={`/get/${id}`} className="button">
          Download for {label}
        </a>
      ))}
      <Link data-for="mobile" to="/download" className="button">
        Get it for your computer
      </Link>
    </>
  )
}
