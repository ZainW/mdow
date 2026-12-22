import type { ReleaseInfo } from '~/lib/github-releases'
import { Download } from './download'
import { Pile } from './pile'

export function Hero({ release }: { release: ReleaseInfo | null }) {
  return (
    <section className="hero">
      <h1>
        Somebody
        <br />
        has to read
        <br />
        all this
      </h1>
      <div className="hero-pitch">
        <p>
          Plans, specs, postmortems, whatever your agent wrote overnight. It’s all markdown now, and
          it’s all for you. Mdow is a fast native reader that makes it look like something worth
          reading.
        </p>
        <Download release={release} />
        <p className="fine-print">Free. Mac, Windows and Linux.</p>
      </div>
      <Pile />
    </section>
  )
}
