import { Link } from '@tanstack/react-router'
import type { DocMeta } from '~/lib/content'

interface DocsNavProps {
  docs: DocMeta[]
  currentSlug: string
}

export function DocsNav({ docs, currentSlug }: DocsNavProps) {
  const current = docs.findIndex((d) => d.slug === currentSlug)
  const prev = docs[current - 1]
  const next = docs[current + 1]

  return (
    <nav className="folder-turn" aria-label="Pagination">
      {prev && (
        <Link to="/docs/$" params={{ _splat: prev.slug }}>
          <span>Previous</span> {prev.title}
        </Link>
      )}
      {next && (
        <Link to="/docs/$" params={{ _splat: next.slug }} className="ml-auto text-right">
          <span>Next</span> {next.title}
        </Link>
      )}
    </nav>
  )
}
