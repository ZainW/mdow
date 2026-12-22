const FACTS = [
  {
    title: 'Its own renderer',
    body: 'No Electron, and no web view behind your markdown. Rune, a Rust UI framework, draws the text, tables and diagrams on the GPU. Only HTML files and printing on the Mac use the system’s WebKit.',
  },
  {
    title: 'Long files open like short ones',
    body: 'Mdow builds only the part of a document near the screen, so a book-length file doesn’t have to be laid out before you can read it.',
  },
  {
    title: 'One app, three systems',
    body: 'The same reader on macOS, Windows and Linux, with ⌘ and the menu bar on the Mac, and Ctrl and your own file manager on the others.',
  },
]

export function LandingEngine() {
  return (
    <section className="engine-band border-y border-[var(--engine-line)] py-20 md:py-28">
      <div className="mx-auto max-w-6xl px-5 sm:px-6">
        <div className="max-w-2xl">
          <h2 className="font-display text-balance title-section">Not a web page in a window.</h2>
          <p className="mt-5 max-w-xl text-lg leading-relaxed text-[var(--engine-muted)]">
            Many markdown apps are a browser with a file menu. Mdow is one Rust program that draws
            every page itself, on Mac, Windows and Linux.
          </p>
        </div>
        <dl className="mt-14 grid gap-x-10 gap-y-8 border-t border-[var(--engine-line)] pt-8 md:grid-cols-3">
          {FACTS.map((f) => (
            <div key={f.title}>
              <dt className="text-[17px] font-medium">{f.title}</dt>
              <dd className="mt-2 text-[15px] leading-relaxed text-[var(--engine-muted)]">
                {f.body}
              </dd>
            </div>
          ))}
        </dl>
      </div>
    </section>
  )
}
