import { Link } from '@tanstack/react-router'
import { GITHUB_URL } from '~/lib/site'

export function SiteHeader() {
  return (
    <header className="site-header">
      <Link to="/" activeOptions={{ exact: true }} className="brand">
        Mdow
      </Link>
      <nav aria-label="Main">
        <Link to="/docs">Docs</Link>
        <Link to="/changelog">Changelog</Link>
        <Link to="/download">Download</Link>
        <a href={GITHUB_URL} className="max-sm:hidden">
          GitHub
        </a>
      </nav>
    </header>
  )
}
