import { useEffect, useState } from 'react'

/** True when the page is scrolled past the threshold. */
export function useScrollPast(thresholdPx: number): boolean {
  const [past, setPast] = useState(false)

  useEffect(() => {
    function onScroll() {
      setPast(window.scrollY > thresholdPx)
    }
    onScroll()
    window.addEventListener('scroll', onScroll, { passive: true })
    return () => window.removeEventListener('scroll', onScroll)
  }, [thresholdPx])

  return past
}
