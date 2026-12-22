import { Link } from '@tanstack/react-router'
import { versionAnchor } from '~/lib/release-format'

const ITEMS = [
  ['Tabs', '1'],
  ['Split view', '1'],
  ['Mermaid diagrams', '10+ kinds'],
  ['LaTeX math', 'x² + y²'],
  ['Syntax colours', '80 langs'],
  ['Search a whole folder', '1'],
  ['Reload when you save', 'auto'],
  ['Light, dark, Omarchy', '3'],
  ['Written in Rust', 'yes'],
]
const VOID = ['Electron', 'Telemetry', 'Your email address']

export function Receipt({ version }: { version: string | undefined }) {
  return (
    <section className="till">
      <div className="wrap">
        <div>
          <h2>Here’s everything you’re getting</h2>
          <p>
            Mdow draws its own pages on your GPU, so there’s no browser hiding behind your markdown.
            Long files open like short ones because it only builds the part you’re looking at.
          </p>
        </div>
        <div className="receipt">
          <p className="receipt-head">
            <strong>Mdow</strong>
            {version && (
              <Link to="/changelog" hash={versionAnchor(version)}>
                {version}
              </Link>
            )}
          </p>
          <dl>
            {ITEMS.map(([name, amount]) => (
              <div key={name}>
                <dt>{name}</dt>
                <dd>{amount}</dd>
              </div>
            ))}
          </dl>
          <dl>
            {VOID.map((name) => (
              <div key={name}>
                <dt>
                  <s>{name}</s>
                </dt>
                <dd>void</dd>
              </div>
            ))}
          </dl>
          <dl className="receipt-total">
            <div>
              <dt>Total</dt>
              <dd>$0.00</dd>
            </div>
          </dl>
          <p className="receipt-thanks">Thank you for reading</p>
        </div>
      </div>
    </section>
  )
}
