declare module 'cloudflare:workers' {
  /** Lets a promise finish after the response has gone out. */
  export function waitUntil(promise: Promise<unknown>): void
}
