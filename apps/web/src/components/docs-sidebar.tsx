import { useId } from 'react'
import { Link } from '@tanstack/react-router'
import type { DocMeta } from '~/lib/content'
import { groupByCategory } from '~/lib/content'
import { cn } from '~/lib/utils'

interface DocsSidebarProps {
  docs: DocMeta[]
  currentSlug: string
  onNavigate?: () => void
}

export function DocsSidebar({ docs, currentSlug, onNavigate }: DocsSidebarProps) {
  const labelId = useId()
  const groups = groupByCategory(docs)

  return (
    <nav className="space-y-7 text-sm" aria-label="Documentation">
      {groups.map((group, i) => (
        <div key={group.category}>
          <p id={`${labelId}-${i}`} className="mb-2 px-3 text-xs font-medium text-faint">
            {group.category}
          </p>
          <ul aria-labelledby={`${labelId}-${i}`} className="space-y-px">
            {group.docs.map((doc) => {
              const active = doc.slug === currentSlug
              return (
                <li key={doc.slug}>
                  <Link
                    to="/docs/$"
                    params={{ _splat: doc.slug }}
                    onClick={onNavigate}
                    aria-current={active ? 'page' : undefined}
                    className={cn(
                      'block rounded-lg px-3 py-3 transition-[background-color,color] duration-150 active:bg-muted lg:py-1.5',
                      active
                        ? 'bg-muted font-medium text-foreground'
                        : 'text-muted-foreground hover:bg-muted/60 hover:text-foreground',
                    )}
                  >
                    {doc.title}
                  </Link>
                </li>
              )
            })}
          </ul>
        </div>
      ))}
    </nav>
  )
}
