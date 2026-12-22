import { Link } from '@tanstack/react-router'
import { sheet } from '~/lib/sheets'

export function Ask() {
  return (
    <section className="ask">
      <div className="wrap">
        <div>
          <h2>Or don’t read it. Ask.</h2>
          <p>
            Open the companion and say <mark>what does this actually want me to do?</mark> Claude
            Code, Codex, Cursor or OpenCode reads the document, or the whole folder, and answers
            beside it. <mark>It’s the agent you already have</mark>, so there’s nothing new to sign
            up for.
          </p>
          <p>
            If it wants to change something, you get a diff with two buttons.{' '}
            <mark>Your files don’t move until you press one.</mark>
          </p>
          <Link to="/docs/$" params={{ _splat: 'ai-companion' }}>
            How the companion works
          </Link>
        </div>
        {(['light', 'dark'] as const).map((theme) => (
          <img
            key={theme}
            src={sheet(`companion-${theme}`)}
            className={theme === 'light' ? 'dark:hidden' : 'hidden dark:block'}
            width={745}
            height={736}
            loading="lazy"
            alt="A suggested edit to README.md, with Decline and Accept buttons"
          />
        ))}
      </div>
    </section>
  )
}
