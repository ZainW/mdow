/** How much paper, and how much time, a set of markdown files comes to. */
export interface PileSize {
  name: string
  files: number
  bytes: number
  /** GitHub cut the listing short. */
  partial?: boolean
}

export const WORDS_PER_PAGE = 500
export const WORDS_PER_MINUTE = 238
const BYTES_PER_WORD = 6
const SHEET_CM = 0.01

const words = (p: PileSize) => p.bytes / BYTES_PER_WORD
const plural = (n: number, unit: string) =>
  `${n.toLocaleString('en-US')} ${unit}${n === 1 ? '' : 's'}`

export const isMarkdown = (path: string) => /\.(md|markdown|mdx)$/i.test(path)

export function centimetres(p: PileSize): number {
  return Math.max(1, Math.ceil(words(p) / WORDS_PER_PAGE)) * SHEET_CM
}

export function hours(p: PileSize): number {
  return words(p) / WORDS_PER_MINUTE / 60
}

export function formatHeight(cm: number): string {
  if (cm < 1) return `${Math.max(1, Math.round(cm * 10))} mm`
  if (cm < 99.5) return `${Math.round(cm)} cm`
  return `${(cm / 100).toFixed(1)} m`
}

export function formatTime(h: number): string {
  const minutes = Math.max(1, Math.round(h * 60))
  return minutes < 60 ? plural(minutes, 'minute') : plural(Math.round(h), 'hour')
}

export function remark(h: number): string {
  if (h < 1) return 'You could do that now. You won’t, but you could.'
  const days = Math.ceil(h / 8)
  if (days === 1) return 'That’s one day with the door shut.'
  const months = Math.round(days / 21)
  if (months < 2) return `Start this morning and you’ll be done in ${days} working days.`
  return `Start this morning and you’ll be done in ${months} months, if nobody writes any more.`
}

/** `owner/name` from whatever was typed or pasted, or null. */
export function parseRepo(typed: string): string | null {
  const match =
    /^(?:https?:\/\/)?(?:www\.)?(?:github\.com\/)?([\w-]+\/[\w.-]+?)(?:\.git)?(?:\/.*)?$/.exec(
      typed.trim(),
    )
  return match?.[1] ?? null
}
