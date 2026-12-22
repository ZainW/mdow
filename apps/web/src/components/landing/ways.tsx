import { useState, type ReactNode } from 'react'
import { sheet } from '~/lib/sheets'
import plan from '../../../content/desk/plan.md?raw'

const WAYS: { name: string; verdict: string; view: ReactNode }[] = [
  {
    name: 'In the terminal',
    verdict: 'You scroll past the part that mattered, twice.',
    view: (
      <pre className="term">
        <b>$ cat plan.md</b>
        {'\n'}
        {plan}
      </pre>
    ),
  },
  {
    name: 'In your editor',
    verdict: 'You came to read. You are now fixing a typo in line 12.',
    view: (
      <pre className="editor">
        {plan.split('\n').map((l, i) => (
          <span key={i} data-kind={l.startsWith('#') ? 'h' : /^[|>`-]/.test(l) ? 'm' : undefined}>
            <i>{i + 1}</i>
            {l || ' '}
            {'\n'}
          </span>
        ))}
      </pre>
    ),
  },
  {
    name: 'On GitHub',
    verdict: 'Lovely. It only took a commit called “asdf”.',
    view: (
      <pre className="term">
        <b>$ git add plan.md</b>
        {'\n'}
        <b>$ git commit -m "asdf"</b>
        {`\n[main 4f1c0de] asdf\n 1 file changed, ${plan.trimEnd().split('\n').length} insertions(+)\n create mode 100644 plan.md\n`}
        <b>$ git push</b>
        {'\nTo github.com:you/somewhere-public.git\n   a11ce5e..4f1c0de  main -> main\n'}
        <b>$ # wait, is this repo public</b>
      </pre>
    ),
  },
  {
    name: 'In Mdow',
    verdict: 'You read it. It says to rename a button.',
    view: (
      <img
        src={sheet('window-plan')}
        width={1650}
        height={1140}
        loading="lazy"
        alt="plan.md open in Mdow, with its flowchart drawn and its risk register set as a table"
      />
    ),
  },
]

export function Ways() {
  const [index, setIndex] = useState(0)
  return (
    <section className="ways">
      <div className="wrap">
        <h2>Four ways to read plan.md</h2>
        <div className="ways-grid">
          <div role="group" aria-label="Ways to read plan.md">
            {WAYS.map((w, i) => (
              <button
                key={w.name}
                type="button"
                aria-pressed={i === index}
                onClick={() => setIndex(i)}
              >
                {w.name}
              </button>
            ))}
          </div>
          <figure>
            <div className="pane">
              {WAYS.map((w, i) => (
                <div key={w.name} data-off={i === index ? undefined : ''}>
                  {w.view}
                </div>
              ))}
            </div>
            <figcaption aria-live="polite">{WAYS[index].verdict}</figcaption>
          </figure>
        </div>
      </div>
    </section>
  )
}
