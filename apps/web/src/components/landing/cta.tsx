import type { ReleaseInfo } from '~/lib/github-releases'
import { DownloadCta } from './download-cta'

interface LandingCtaProps {
  release: ReleaseInfo | null
}

export function LandingCta({ release }: LandingCtaProps) {
  return (
    <section className="border-t border-border-subtle py-16 md:py-20">
      <div className="mx-auto flex max-w-6xl flex-col gap-8 px-5 sm:px-6 md:flex-row md:items-end md:justify-between">
        <div>
          <h2 className="font-display max-w-2xl text-4xl leading-[1.15] sm:text-5xl sm:leading-[1.08]">
            Open something worth reading.
          </h2>
          <p className="mt-4 text-lg leading-relaxed text-muted-foreground">
            Free and open source, for macOS and Linux.
          </p>
        </div>
        <DownloadCta release={release} className="w-full max-w-72 md:w-auto" />
      </div>
    </section>
  )
}
