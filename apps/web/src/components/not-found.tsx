import { Link } from '@tanstack/react-router'
import { sheet } from '~/lib/sheets'
import { GITHUB_URL } from '~/lib/site'

export function NotFound() {
  return (
    <div className="missing">
      <p className="missing-head">Missing</p>
      <img src={sheet('sheet-todo')} width={1000} height={1367} alt="" />
      <h1>One page</h1>
      <p>
        Last seen at this exact address. White, rectangular, answers to “404”. Was probably going to
        be read later. If found, please don’t summarise it.
      </p>
      <nav aria-label="Where to go instead">
        <Link to="/">
          <span>Home</span>
        </Link>
        <Link to="/docs">
          <span>Docs</span>
        </Link>
        <Link to="/download">
          <span>Download</span>
        </Link>
        <Link to="/changelog">
          <span>Changelog</span>
        </Link>
        <a href={GITHUB_URL}>
          <span>GitHub</span>
        </a>
      </nav>
    </div>
  )
}
