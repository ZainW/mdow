import { Link, useRouter } from '@tanstack/react-router'
import { RELEASES_URL } from '~/lib/site'

/** When a page's data doesn't load, which is mostly a dropped connection. */
export function PageError() {
  const router = useRouter()
  return (
    <div className="missing" role="alert">
      <p className="missing-head">Jammed</p>
      <h1>This page got stuck</h1>
      <p>It didn’t load all the way. Check your connection, then try it again.</p>
      <nav aria-label="What to do instead">
        <button type="button" onClick={() => router.invalidate()}>
          <span>Try again</span>
        </button>
        <Link to="/">
          <span>Home</span>
        </Link>
        <a href={RELEASES_URL}>
          <span>Releases</span>
        </a>
      </nav>
    </div>
  )
}
