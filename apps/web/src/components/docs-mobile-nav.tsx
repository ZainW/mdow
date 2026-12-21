import { useCallback, useEffect, useRef, useState } from 'react'
import type { DocMeta } from '~/lib/content'
import { useFocusTrap } from '~/hooks/use-focus-trap'
import { useNavPanel } from '~/hooks/use-nav-panel'
import { DocsSidebar } from './docs-sidebar'
import { CloseIcon, MenuIcon } from './icons'
import { BodyPortal } from './ui/body-portal'

interface DocsMobileNavProps {
  docs: DocMeta[]
  currentSlug: string
}

export function DocsMobileNav({ docs, currentSlug }: DocsMobileNavProps) {
  const [open, setOpen] = useState(false)
  const panelRef = useRef<HTMLDivElement>(null)
  const current = docs.find((d) => d.slug === currentSlug)

  const close = useCallback(() => setOpen(false), [])

  useFocusTrap(open, panelRef)
  useNavPanel(open, close, '64rem')

  useEffect(close, [close, currentSlug])

  return (
    <>
      <button
        type="button"
        onClick={() => setOpen(true)}
        className="relative inline-flex h-9 min-w-0 max-w-[55%] shrink-0 items-center gap-2 rounded-lg border border-border bg-card px-3 text-sm font-medium transition-[scale,background-color] duration-150 before:absolute before:inset-x-0 before:-inset-y-[5px] active:scale-[0.97] active:bg-muted motion-reduce:active:scale-100"
        aria-expanded={open}
        aria-label={`Documentation menu${current ? `, current page ${current.title}` : ''}`}
      >
        <MenuIcon className="size-4 shrink-0 text-muted-foreground" />
        <span className="truncate">{current?.title ?? 'Menu'}</span>
      </button>
      {/* Portaled: the sticky docs bar uses backdrop-filter, which would
          otherwise become the containing block for this fixed drawer. */}
      <BodyPortal>
        <div
          data-open={open || undefined}
          className="nav-overlay fixed inset-0 z-modal bg-foreground/15 backdrop-blur-[2px] dark:bg-black/50"
          onClick={close}
          aria-hidden
        />
        <div
          ref={panelRef}
          role="dialog"
          aria-modal="true"
          aria-label="Documentation"
          data-open={open || undefined}
          inert={!open}
          className="nav-drawer fixed inset-y-0 left-0 z-modal w-80 max-w-[85vw] overflow-y-auto border-r border-border bg-background px-3 pb-[max(1.5rem,env(safe-area-inset-bottom))] pt-[max(1rem,env(safe-area-inset-top))] shadow-[16px_0_48px_-16px_hsl(var(--shadow-color)/0.3)]"
        >
          <div className="mb-4 flex items-center justify-between pl-3">
            <span className="text-sm font-semibold">Documentation</span>
            <button
              type="button"
              onClick={close}
              className="btn btn-ghost size-11 rounded-lg p-0"
              aria-label="Close menu"
            >
              <CloseIcon className="size-5" />
            </button>
          </div>
          <DocsSidebar docs={docs} currentSlug={currentSlug} onNavigate={close} />
        </div>
      </BodyPortal>
    </>
  )
}
