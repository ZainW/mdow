import { useEffect } from 'react'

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
