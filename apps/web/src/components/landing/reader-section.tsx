import { AppWindow } from './app-window'

const PRINCIPLES = [
  {
    title: 'Your files stay yours',
    body: 'Mdow never edits a file on its own. When an agent suggests a change, you see the diff and decide.',
  },
  {
    title: 'No account',
    body: 'Open a file or folder, or drop one on the window. The companion uses an agent you already have installed and signed in.',
  },
  {
    title: 'Plain files',
    body: 'Markdown, MDX and HTML, read from disk. Nothing to import or sync, and no telemetry.',
  },
]

export function LandingReaderSection() {
  return (
    <section className="border-y border-border-subtle bg-surface/70 py-20 md:py-28 dark:bg-surface">
      <div className="mx-auto grid max-w-6xl items-center gap-14 px-5 sm:px-6 lg:grid-cols-[minmax(0,5fr)_minmax(0,7fr)] lg:gap-16">
        <div>
          <h2 className="font-display text-4xl leading-[1.15] sm:text-5xl sm:leading-[1.08]">
            Write in your editor.
            <br />
            Read in Mdow.
          </h2>
          <p className="mt-5 text-lg leading-relaxed text-muted-foreground">
            Mdow opens the files you already have, sets them in Charter at a comfortable width, and
            keeps your place when they change.
          </p>
          <dl className="mt-10 space-y-6">
            {PRINCIPLES.map((p) => (
              <div key={p.title}>
                <dt className="font-medium">{p.title}</dt>
                <dd className="mt-1 text-[15px] leading-relaxed text-muted-foreground">{p.body}</dd>
              </div>
            ))}
          </dl>
        </div>
        <AppWindow
          name="outline"
          alt="Mdow's outline sidebar highlighting the current section of a long document, with a list, a table, a blockquote and a formula"
        />
      </div>
    </section>
  )
}
