import { useEffect, useRef, useState, type CSSProperties, type PointerEvent } from 'react'
import { sheet } from '~/lib/sheets'

/** Where each sheet lies, as a share of the desk, and how it's turned. Later ones are on top. */
const SHEETS = [
  { id: 'rfc-0042', title: 'RFC 0042: tabs, spaces, peace', x: 0.61, y: 0.2, r: -9 },
  { id: 'todo', title: 'TODO', x: 0.79, y: 0.08, r: 9 },
  { id: 'lasagne', title: 'Nonna’s lasagne', x: 0.5, y: 0.44, r: 7 },
  { id: 'postmortem', title: 'Postmortem: the Friday deploy', x: 0.76, y: 0.36, r: -6 },
  { id: 'plan', title: 'Implementation plan: rename a button', x: 0.63, y: 0.14, r: 3 },
]

/** Above this many pixels a frame a sheet was thrown, and keeps going. */
const THROWN = 14
const FRAME_MS = 1000 / 60

/** Offsets from where the sheet was dealt. Speeds are per frame at 60 a second. */
interface Body {
  x: number
  y: number
  r: number
  vx: number
  vy: number
  vr: number
  held: boolean
  gone: boolean
}

const atRest = (r: number): Body => ({
  x: 0,
  y: 0,
  r,
  vx: 0,
  vy: 0,
  vr: 0,
  held: false,
  gone: false,
})

/** Sheets of paper to pick up, move and throw off the desk. */
export function Pile() {
  const desk = useRef<HTMLDivElement>(null)
  const els = useRef<(HTMLDivElement | null)[]>([])
  const bodies = useRef(SHEETS.map((s) => atRest(s.r)))
  const order = useRef(SHEETS.map((_, i) => i))
  const frame = useRef(0)
  const last = useRef(0)
  const [left, setLeft] = useState(SHEETS.length)
  const [round, setRound] = useState(0)

  useEffect(() => () => cancelAnimationFrame(frame.current), [])

  const place = (i: number) => {
    const { x, y, r } = bodies.current[i]
    const el = els.current[i]!
    el.style.translate = `${x}px ${y}px`
    el.style.rotate = `${r}deg`
  }

  /** Takes a sheet over from the deal, wherever that has got to. */
  const take = (i: number) => {
    const el = els.current[i]!
    const deal = el.getAnimations()
    if (deal.length === 0) return
    const { translate, rotate } = getComputedStyle(el)
    const [x, y] = translate.split(' ').map(parseFloat)
    Object.assign(bodies.current[i], { x: x || 0, y: y || 0, r: parseFloat(rotate) || 0 })
    place(i)
    deal.forEach((a) => a.cancel())
  }

  const clear = (i: number) => {
    bodies.current[i].gone = true
    els.current[i]!.style.visibility = 'hidden'
    setLeft(bodies.current.filter((b) => !b.gone).length)
  }

  const step = (now: number) => {
    const t = Math.min(3, (now - last.current) / FRAME_MS)
    last.current = now
    let moving = false
    bodies.current.forEach((b, i) => {
      if (b.held || b.gone || (!b.vx && !b.vy)) return
      const thrown = Math.hypot(b.vx, b.vy) > THROWN
      const drag = (thrown ? 1.01 : 0.9) ** t
      b.vx *= drag
      b.vy = b.vy * drag + (thrown ? 0.7 * t : 0)
      b.vr *= 0.98 ** t
      b.x += b.vx * t
      b.y += b.vy * t
      b.r += b.vr * t
      place(i)
      const box = els.current[i]!.getBoundingClientRect()
      if (
        box.right < -60 ||
        box.left > innerWidth + 60 ||
        box.top > innerHeight + 60 ||
        box.bottom < -400
      )
        clear(i)
      else if (Math.hypot(b.vx, b.vy) < 0.15) b.vx = b.vy = b.vr = 0
      else moving = true
    })
    frame.current = moving ? requestAnimationFrame(step) : 0
  }
  const run = () => {
    if (frame.current) return
    last.current = performance.now()
    frame.current = requestAnimationFrame(step)
  }

  const grab = (i: number) => (e: PointerEvent<HTMLDivElement>) => {
    const b = bodies.current[i]
    if (e.button !== 0 || b.held) return
    const el = e.currentTarget
    el.setPointerCapture(e.pointerId)
    take(i)
    order.current = [...order.current.filter((n) => n !== i), i]
    order.current.forEach((n, z) => (els.current[n]!.style.zIndex = String(z + 1)))
    b.held = true
    b.vx = b.vy = b.vr = 0
    let { clientX: x, clientY: y, timeStamp: t } = e
    // Which half was grabbed decides which way it spins.
    const box = el.getBoundingClientRect()
    const side = y < box.top + box.height / 2 ? 1 : -1
    const move = (m: globalThis.PointerEvent) => {
      if (m.pointerId !== e.pointerId) return
      const frames = Math.max(m.timeStamp - t, 1) / FRAME_MS
      const dx = m.clientX - x
      const dy = m.clientY - y
      b.x += dx
      b.y += dy
      b.r += dx * 0.02 * side
      b.vx = b.vx * 0.4 + (dx / frames) * 0.6
      b.vy = b.vy * 0.4 + (dy / frames) * 0.6
      x = m.clientX
      y = m.clientY
      t = m.timeStamp
      place(i)
    }
    const drop = (u: globalThis.PointerEvent) => {
      if (u.pointerId !== e.pointerId) return
      b.held = false
      if (u.type === 'pointercancel' || u.timeStamp - t > 80) b.vx = b.vy = 0
      b.vr = b.vx * 0.06 * side
      // Let go with most of it over the edge, and it falls off.
      const edge = desk.current!.getBoundingClientRect()
      const now = el.getBoundingClientRect()
      const middle = now.left + now.width / 2
      if (middle < edge.left || middle > edge.right || now.top + now.height / 2 > edge.bottom)
        b.vy = Math.max(b.vy, THROWN + 1)
      el.removeEventListener('pointermove', move)
      el.removeEventListener('pointerup', drop)
      el.removeEventListener('pointercancel', drop)
      run()
    }
    el.addEventListener('pointermove', move)
    el.addEventListener('pointerup', drop)
    el.addEventListener('pointercancel', drop)
  }

  const throwTop = () => {
    const i = [...order.current].reverse().find((n) => {
      const b = bodies.current[n]
      return !b.gone && Math.hypot(b.vx, b.vy) <= THROWN
    })
    if (i === undefined) return
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return clear(i)
    take(i)
    Object.assign(bodies.current[i], { vx: 26, vy: -13, vr: 2.4 })
    run()
  }

  const deal = () => {
    bodies.current = SHEETS.map((s) => atRest(s.r))
    order.current = SHEETS.map((_, i) => i)
    setLeft(SHEETS.length)
    setRound((n) => n + 1)
  }

  return (
    <div ref={desk} className="desk">
      {SHEETS.map((s, i) => (
        <div
          key={`${round}-${s.id}`}
          ref={(el) => {
            els.current[i] = el
          }}
          className="sheet"
          style={{ '--x': s.x, '--y': s.y, '--i': i, rotate: `${s.r}deg` } as CSSProperties}
          onPointerDown={grab(i)}
        >
          <img
            src={sheet(`sheet-${s.id}`)}
            width={1000}
            height={1367}
            alt={`${s.title}, drawn by Mdow`}
            draggable={false}
          />
        </div>
      ))}
      <div className="tray">
        <p aria-live="polite">
          <strong>{left}</strong> unread
        </p>
        <button type="button" onClick={left > 0 ? throwTop : deal}>
          {left > 0 ? 'Throw one away' : 'More just came in'}
        </button>
      </div>
    </div>
  )
}
