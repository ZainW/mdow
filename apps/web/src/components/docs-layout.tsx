import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react'
import { Link } from '@tanstack/react-router'
import type { DocMeta } from '~/lib/content'
import type { SearchEntry } from '~/lib/search-index'
import { DocsSearchDialog, DocsSearchTrigger } from './docs-search'
import { DocsToc, type TocItem } from './docs-toc'

interface DocsLayoutProps {
  docs: DocMeta[]
  searchEntries: SearchEntry[]
  currentSlug: string
  headings: TocItem[]
  children: ReactNode
}

/** A folder: a tab for each page, and the page that's out on top. */
export function DocsLayout({
  docs,
  searchEntries,
  currentSlug,
  headings,
  children,
}: DocsLayoutProps) {
  const [searchOpen, setSearchOpen] = useState(false)
  const openSearch = useCallback(() => setSearchOpen(true), [])
  const tabs = useRef<HTMLElement>(null)

  // On a phone the tabs scroll sideways, and the current one can start out of sight.
  useEffect(() => {
    const nav = tabs.current
    const tab = nav?.querySelector<HTMLElement>('[aria-current="page"]')
    if (nav && tab) nav.scrollLeft = tab.offsetLeft - (nav.clientWidth - tab.offsetWidth) / 2
  }, [currentSlug])

  return (
    <div className="folder">
      <div className="folder-top">
        <DocsSearchTrigger onOpen={openSearch} />
        <nav ref={tabs} aria-label="Documentation">
          {docs.map((doc) => (
            <Link key={doc.slug} to="/docs/$" params={{ _splat: doc.slug }}>
              {doc.title}
            </Link>
          ))}
        </nav>
      </div>
      <div className="folder-page">
        {children}
        <DocsToc headings={headings} />
      </div>
      <DocsSearchDialog entries={searchEntries} open={searchOpen} onOpenChange={setSearchOpen} />
    </div>
  )
}
