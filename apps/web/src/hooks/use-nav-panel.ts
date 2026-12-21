import { useEffect } from 'react'

/**
 * While a small-screen menu or drawer is open: lock page scroll, and close it on
 * Escape or once the window is wide enough (`hiddenFrom`) that its button is gone.
 * `close` must be stable.
 */
export function useNavPanel(open: boolean, close: () => void, hiddenFrom: string) {
  useEffect(() => {
    if (!open) return
    const wide = window.matchMedia(`(min-width: ${hiddenFrom})`)
    function onWide(e: MediaQueryListEvent) {
      if (e.matches) close()
    }
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === 'Escape') close()
    }
    document.body.style.overflow = 'hidden'
    wide.addEventListener('change', onWide)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      document.body.style.overflow = ''
      wide.removeEventListener('change', onWide)
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [open, close, hiddenFrom])
}
