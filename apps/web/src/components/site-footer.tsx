import { Link } from '@tanstack/react-router'
import { useTheme } from '~/hooks/use-theme'
import { AUTHOR, GITHUB_URL, LICENSE_URL } from '~/lib/site'

export function SiteFooter() {
  const { toggleTheme } = useTheme()
  return (
    <footer className="site-footer wrap">
      <Link to="/docs">Docs</Link>
      <Link to="/changelog">Changelog</Link>
      <Link to="/download">Download</Link>
      <a href={GITHUB_URL}>GitHub</a>
      <a href={LICENSE_URL}>MIT License</a>
      <button type="button" onClick={toggleTheme}>
        {/* Both are rendered and CSS shows one, so the server's markup fits either theme. */}
        <span className="dark:hidden">Lights off</span>
        <span className="hidden dark:inline">Lights on</span>
      </button>
      <a href={AUTHOR.url}>{AUTHOR.name}</a>
    </footer>
  )
}
