import { useState } from 'react'
import { SYSTEMS } from '~/lib/download-links'
import type { ReleaseInfo } from '~/lib/github-releases'
import { Download } from './download'

const STAMPS = ['Read', 'Noted', 'Filed', 'Read twice', 'Understood', 'No']
const MOST_STAMPS = 12

/** Clicking anywhere on it leaves a stamp. */
export function ClearDesk({ release }: { release: ReleaseInfo | null }) {
  const [stamps, setStamps] = useState([{ n: 0, x: 62, y: 20, r: -12 }])
  return (
    <section
      className="clear-desk"
      onClick={(e) => {
        if ((e.target as HTMLElement).closest('a')) return
        const box = e.currentTarget.getBoundingClientRect()
        const x = ((e.clientX - box.left) / box.width) * 100
        const y = ((e.clientY - box.top) / box.height) * 100
        setStamps((s) => {
          const n = s[s.length - 1].n + 1
          return [...s.slice(1 - MOST_STAMPS), { n, x, y, r: ((n * 47) % 38) - 19 }]
        })
      }}
    >
      {stamps.map(({ n, x, y, r }) => (
        <span
          key={n}
          className="stamp"
          data-down=""
          style={{ left: `${x}%`, top: `${y}%`, rotate: `${r}deg` }}
          aria-hidden
        >
          {STAMPS[n % STAMPS.length]}
        </span>
      ))}
      <div className="wrap">
        <h2>Clear your desk</h2>
        <div>
          <Download release={release} />
          <ul>
            {SYSTEMS.map((s) => (
              <li key={s.id}>
                <strong>{s.label}</strong> {s.needs}
              </li>
            ))}
          </ul>
        </div>
      </div>
    </section>
  )
}
