import { vi } from 'vitest'

/** Stands in for `cloudflare:workers`, which only the Worker has. */
export const waitUntil = vi.fn((promise: Promise<unknown>) => void promise.catch(() => {}))
