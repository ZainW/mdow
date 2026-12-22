import { useRef, useState, type CSSProperties, type FormEvent, type ReactNode } from 'react'
import {
  centimetres,
  formatHeight,
  formatTime,
  hours,
  isMarkdown,
  parseRepo,
  remark,
  WORDS_PER_MINUTE,
  WORDS_PER_PAGE,
  type PileSize,
} from '~/lib/reading-pile'
import piles from './piles.json'

/** How many centimetres tall the view can be. */
const views = [18, 60, 130, 320, 900]

/** Something to stand beside the paper, tallest first. Both sizes are in centimetres. */
const THINGS: { name: string; height: number; width: number; shape: ReactNode }[] = [
  {
    name: 'A giraffe',
    height: 520,
    width: 286,
    shape: (
      <path d="M10 6 18 0 20 5 28 9 26 14 18 13 26 52 48 56Q54 60 52 68L50 100H46L45 72 42 71 40 100H36L36 70 27 68 27 100H23L21 66 17 56 12 13Z" />
    ),
  },
  {
    name: 'A door',
    height: 203,
    width: 85.3,
    shape: <path fillRule="evenodd" d="M0 0H42V100H0ZM6 7H36V44H6ZM6 52H36V92H6Z" />,
  },
  {
    name: 'A chair',
    height: 88,
    width: 44,
    shape: <path d="M2 0H9V50H48V100H41V58H9V100H2ZM9 6H14V44H9Z" />,
  },
  {
    name: 'A cat',
    height: 28,
    width: 22.4,
    shape: (
      <path
        transform="translate(-20)"
        d="M26 100Q14 62 32 42 22 34 24 6L38 18H54L68 6Q70 34 60 42 82 62 74 88 92 92 94 74L99 76Q98 100 76 100Z"
      />
    ),
  },
  {
    name: 'A mug',
    height: 9.5,
    width: 9.5,
    shape: (
      <>
        <path d="M8 6H72V88Q72 98 62 98H18Q8 98 8 88Z" />
        <path
          d="M72 24H84Q98 24 98 44T84 66H72"
          fill="none"
          stroke="currentColor"
          strokeWidth="9"
        />
      </>
    ),
  },
]

export function Depth() {
  const [pile, setPile] = useState<PileSize>(piles[0])
  const [message, setMessage] = useState('')
  const [busy, setBusy] = useState(false)
  const folder = useRef<HTMLInputElement>(null)
  const request = useRef<AbortController>(null)
  const cm = centimetres(pile)
  const view = views.find((v) => cm < v * 0.82) ?? Math.ceil(cm * 1.25)
  const thing = THINGS.find((t) => t.height < view * 0.9)!

  const show = (p: PileSize) => {
    // A slow answer from GitHub mustn't replace what was picked while waiting.
    request.current?.abort()
    setMessage('')
    setPile(p)
  }

  const weigh = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    const repo = parseRepo(String(new FormData(e.currentTarget).get('repo')))
    if (!repo) return setMessage('Type it as owner/name, like rust-lang/rfcs.')
    setBusy(true)
    setMessage('')
    const asked = new AbortController()
    request.current = asked
    try {
      const res = await fetch(`https://api.github.com/repos/${repo}/git/trees/HEAD?recursive=1`, {
        signal: AbortSignal.any([asked.signal, AbortSignal.timeout(15_000)]),
      })
      if (res.status === 403 || res.status === 429)
        return setMessage('GitHub has had enough of us for an hour. A folder still works.')
      if (!res.ok) return setMessage(`Couldn’t find a public repo called ${repo}.`)
      const { tree, truncated } = (await res.json()) as {
        tree: { path: string; type: string; size?: number }[]
        truncated: boolean
      }
      const files = tree.filter((f) => f.type === 'blob' && isMarkdown(f.path))
      if (files.length === 0) return setMessage(`${repo} has no markdown at all. Lucky.`)
      show({
        name: repo,
        files: files.length,
        bytes: files.reduce((n, f) => n + (f.size ?? 0), 0),
        partial: truncated,
      })
    } catch {
      if (!asked.signal.aborted) setMessage('Couldn’t reach GitHub. Pick a folder instead.')
    } finally {
      setBusy(false)
    }
  }

  const count = (list: FileList | null) => {
    if (!list?.length) return
    const files = [...list].filter(
      (f) => isMarkdown(f.name) && !f.webkitRelativePath.includes('/node_modules/'),
    )
    if (files.length === 0) return setMessage('No markdown in there. Enjoy it while it lasts.')
    show({
      name: `${list[0].webkitRelativePath.split('/')[0]}/`,
      files: files.length,
      bytes: files.reduce((n, f) => n + f.size, 0),
    })
  }

  return (
    <section className="depth">
      <div className="wrap depth-grid">
        <div>
          <h2>How deep is your pile?</h2>
          <form onSubmit={weigh}>
            <label htmlFor="pile-repo">A GitHub repo</label>
            <div>
              <input
                id="pile-repo"
                name="repo"
                placeholder="rust-lang/rfcs"
                autoCapitalize="off"
                autoCorrect="off"
                spellCheck={false}
                autoComplete="off"
                enterKeyHint="go"
                onChange={() => setMessage('')}
                aria-describedby="pile-message"
              />
              <button type="submit" disabled={busy}>
                {busy ? 'Stacking…' : 'Print it all'}
              </button>
            </div>
          </form>
          <p id="pile-message" role="status">
            {message}
          </p>
          <div className="samples" role="group" aria-label="Examples">
            {piles.map((p) => (
              <button
                key={p.name}
                type="button"
                aria-pressed={p.name === pile.name}
                onClick={() => show(p)}
              >
                {p.name}
              </button>
            ))}
            <button type="button" onClick={() => folder.current?.click()}>
              Your own folder…
            </button>
          </div>
          <input
            ref={(el) => {
              folder.current = el
              el?.setAttribute('webkitdirectory', '')
            }}
            type="file"
            hidden
            onChange={(e) => {
              count(e.target.files)
              e.target.value = ''
            }}
          />
          <div className="verdict" aria-live="polite">
            <p>
              <strong>{formatTime(hours(pile))}</strong>
              of reading in {pile.partial ? 'at least ' : ''}
              {pile.files.toLocaleString('en-US')} markdown {pile.files === 1 ? 'file' : 'files'}.
            </p>
            <p>{remark(hours(pile))}</p>
          </div>
        </div>
        <figure>
          <div
            className="to-scale"
            role="img"
            aria-label={`Printed out, ${pile.name} is a stack ${formatHeight(cm)} tall`}
            style={
              {
                '--view': view,
                '--cm': cm,
                '--thing-width': thing.width,
                '--thing-height': thing.height,
              } as CSSProperties
            }
          >
            <div className="thing">
              <svg
                key={thing.name}
                viewBox={`0 0 ${(thing.width / thing.height) * 100} 100`}
                fill="currentColor"
                aria-hidden
              >
                {thing.shape}
              </svg>
              <span>{thing.name}</span>
            </div>
            <div className="stack">
              <span>{formatHeight(cm)}</span>
            </div>
          </div>
          <figcaption>
            {pile.name}, printed single-sided. To scale, at {WORDS_PER_PAGE} words a page and{' '}
            {WORDS_PER_MINUTE} words a minute.
          </figcaption>
        </figure>
      </div>
    </section>
  )
}
