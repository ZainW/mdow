import { useCallback, useEffect, useRef, useState } from 'react'
import { Link, useRouterState } from '@tanstack/react-router'
import { useFocusTrap } from '~/hooks/use-focus-trap'
import { useNavPanel } from '~/hooks/use-nav-panel'
import { btnPrimary } from '~/lib/button-styles'
import { GITHUB_URL, NAV_LINKS } from '~/lib/site'
import { cn } from '~/lib/utils'
import { CloseIcon, ExternalIcon, MenuIcon } from './icons'
import { BodyPortal } from './ui/body-portal'

const rowClass =
  '-mx-5 flex min-h-12 items-center border-b border-border-subtle px-5 text-base active:bg-muted'

export function SiteMobileNav() {
  const [open, setOpen] = useState(false)
  const menuRef = useRef<HTMLDivElement>(null)
  const pathname = useRouterState({ select: (s) => s.location.pathname })
  const close = useCallback(() => setOpen(false), [])

  // The trap holds the menu button too, so Tab can reach Close.
  useFocusTrap(open, menuRef)
  useNavPanel(open, close, '48rem')

  useEffect(close, [close, pathname])

  useEffect(() => {
    if (!open) return
    const behind = document.querySelectorAll('main, footer')
    for (const el of behind) el.setAttribute('inert', '')
    return () => {
      for (const el of behind) el.removeAttribute('inert')
    }
  }, [open])

  return (
    <div ref={menuRef} className="md:hidden">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        className="btn btn-ghost ml-1 size-11 rounded-lg p-0"
        aria-expanded={open}
        aria-controls="mobile-nav"
        aria-label={open ? 'Close menu' : 'Open menu'}
      >
        {open ? <CloseIcon className="size-5" /> : <MenuIcon className="size-5" />}
      </button>
      {/* Portaled: the header's backdrop-filter would otherwise contain this
          fixed overlay to the header's own box. */}
      <BodyPortal>
        <div
          data-open={open || undefined}
          className="nav-overlay fixed inset-0 top-[calc(4rem+env(safe-area-inset-top))] z-[99] bg-background/60 backdrop-blur-sm md:hidden"
          aria-hidden
          onClick={close}
        />
      </BodyPortal>
      <div
        id="mobile-nav"
        data-open={open || undefined}
        inert={!open}
        className={cn(
          'nav-drop absolute inset-x-0 top-16 z-modal border-b border-border-subtle bg-background px-5 pt-2',
          'pb-[max(1.25rem,env(safe-area-inset-bottom))]',
        )}
      >
        <nav aria-label="Mobile" className="flex flex-col">
          {NAV_LINKS.map((link) => (
            <Link
              key={link.to}
              to={link.to}
              onClick={close}
              className={rowClass}
              activeProps={{ className: 'text-foreground' }}
              inactiveProps={{ className: 'text-muted-foreground' }}
            >
              {link.label}
            </Link>
          ))}
          <a
            href={GITHUB_URL}
            target="_blank"
            rel="noopener noreferrer"
            className={cn(rowClass, 'justify-between text-muted-foreground')}
          >
            GitHub
            <ExternalIcon className="size-4" />
          </a>
        </nav>
        <Link to="/download" onClick={close} className={btnPrimary('lg', 'mt-5 w-full')}>
          Download Mdow
        </Link>
      </div>
    </div>
  )
}
