import { useEffect, useRef, useState } from 'react'
import { sheet } from '~/lib/sheets'

/** The pen marks, over a 1500 by 1841 render, in the order they were made. */
const MARKS = [
  // Around the table's last length
  'M770 634C800 612 905 612 916 654 922 690 800 700 768 676 752 660 760 640 784 630',
  'M960 640C1010 610 1040 590 1076 560',
  // Round the flowchart's loop
  'M640 962C760 1004 960 1012 1070 990',
  'M1078 994l-22-14M1078 994l-24 12',
  // Credentials, struck out
  'M96 1276C240 1262 380 1282 512 1266',
  'M100 1290C250 1278 390 1296 506 1284',
  // Line 288
  'M430 1186C520 1172 720 1176 726 1216 728 1252 540 1258 440 1248 392 1240 392 1200 440 1184',
  'M744 1210C800 1190 840 1180 880 1180',
  // The k
  'M590 1522C606 1506 664 1508 672 1546 674 1580 604 1584 590 1562 580 1546 584 1530 596 1520',
  'M690 1556C740 1590 780 1620 800 1656',
]

const NOTES = [
  { x: 1000, y: 520, text: ['longer than', 'the thing it', 'summarises??'], at: 1 },
  { x: 960, y: 1082, text: ['oh. it’s a circle.'], at: 3 },
  { x: 540, y: 1318, text: ['absolutely not'], at: 5, small: true },
  { x: 900, y: 1206, text: ['FOUND IT'], at: 7 },
  { x: 700, y: 1726, text: ['I did not read this'], at: 9 },
]

export function Memo() {
  const ref = useRef<HTMLElement>(null)
  const [marked, setMarked] = useState(false)
  useEffect(() => {
    const seen = new IntersectionObserver(
      ([entry]) => {
        if (entry.isIntersecting) {
          setMarked(true)
          seen.disconnect()
        }
      },
      { threshold: 0.35 },
    )
    seen.observe(ref.current!)
    return () => seen.disconnect()
  }, [])

  return (
    <section className="memo">
      <div className="wrap memo-grid">
        <div>
          <h2>You find things when you read</h2>
          <p>
            This is a real file, drawn by Mdow. As raw markdown it’s 35 lines of pipes and arrows,
            and you’d have typed “k” again.
          </p>
          <dl>
            <div>
              <dt>Tables line up</dt>
              <dd>so 301 is obviously more than 290.</dd>
            </div>
            <div>
              <dt>Mermaid is a picture</dt>
              <dd>so you can see it going round in circles.</dd>
            </div>
            <div>
              <dt>The page is a page</dt>
              <dd>
                set in Charter, at a width your eyes can cross. Code has its colours, notes stand
                out.
              </dd>
            </div>
          </dl>
        </div>
        <figure ref={ref} data-marked={marked ? '' : undefined}>
          <img
            src={sheet('memo')}
            width={1500}
            height={1841}
            loading="lazy"
            alt="A document called Task complete, from your agent, with a table, a flowchart, a task list, code and a note, marked up in red pen"
          />
          <svg viewBox="0 0 1500 1841" aria-hidden>
            {MARKS.map((d, i) => (
              <path
                key={d}
                d={d}
                pathLength={1}
                style={{ transitionDelay: `${300 + i * 260}ms` }}
              />
            ))}
            {NOTES.map((n) => (
              <text
                key={n.x}
                x={n.x}
                y={n.y - (n.text.length - 1) * 66}
                className={n.small ? 'pen-small' : undefined}
                style={{ transitionDelay: `${500 + n.at * 260}ms` }}
                transform={`rotate(-4 ${n.x} ${n.y})`}
              >
                {n.text.map((t, i) => (
                  <tspan key={t} x={n.x} dy={i ? 66 : 0}>
                    {t}
                  </tspan>
                ))}
              </text>
            ))}
          </svg>
        </figure>
      </div>
    </section>
  )
}
