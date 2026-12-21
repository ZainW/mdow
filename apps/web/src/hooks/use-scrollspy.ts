import { useEffect, useState } from 'react'

/** Just below the sticky header, where an anchor link puts its heading. */
const READING_LINE = 100

/**
 * Returns the id of the section being read: the last heading above the reading
 * line, or the last heading of all once the page can't scroll further.
 */
export function useScrollspy(ids: string[]): string | null {
  const [active, setActive] = useState<string | null>(null)

  useEffect(() => {
    if (ids.length === 0) {
      setActive(null)
      return
    }

    function update() {
      const atEnd =
        window.scrollY > 0 &&
        window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 2
      let current = ids[0]
      for (const id of ids) {
        const el = document.getElementById(id)
        if (el && el.getBoundingClientRect().top <= READING_LINE) current = id
      }
      setActive(atEnd ? ids[ids.length - 1] : current)
    }

    update()
    window.addEventListener('scroll', update, { passive: true })
    window.addEventListener('resize', update)
    return () => {
      window.removeEventListener('scroll', update)
      window.removeEventListener('resize', update)
    }
  }, [ids])

  return active
}
