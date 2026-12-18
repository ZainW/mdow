import { useEffect, useState } from 'react'

/** Returns ⌘ on Mac, Ctrl elsewhere. Empty string until mounted (SSR-safe). */
export function useModKey(): string {
  const [mod, setMod] = useState('')

  useEffect(() => {
    const isMac = /Mac|iPhone|iPad|iPod/.test(navigator.platform)
    setMod(isMac ? '⌘' : 'Ctrl')
  }, [])

  return mod
}

/** A shortcut as Mdow writes it: "⌘K" on the Mac, "Ctrl+K" elsewhere. */
export function formatShortcut(modKey: string, key: string): string {
  if (!modKey) return key
  return modKey === '⌘' ? `⌘${key}` : `${modKey}+${key}`
}
