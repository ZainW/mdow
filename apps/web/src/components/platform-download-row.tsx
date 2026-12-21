import type { ReactNode } from 'react'
import { DownloadIcon } from './icons'
import type { PlatformId } from '~/lib/download-links'

export interface DownloadFormat {
  label: string
  url: string
}

interface PlatformDownloadRowProps {
  id: PlatformId
  icon: ReactNode
  platform: string
  description: string
  formats: DownloadFormat[]
}

export function PlatformDownloadRow({
  id,
  icon,
  platform,
  description,
  formats,
}: PlatformDownloadRowProps) {
  return (
    <div className="flex flex-col gap-4 px-5 py-5 sm:flex-row sm:items-center sm:justify-between sm:px-6">
      <div className="flex items-center gap-4">
        <span
          className="flex size-10 shrink-0 items-center justify-center rounded-xl border border-border-subtle bg-surface"
          aria-hidden
        >
          {icon}
        </span>
        <div>
          <h3 className="flex items-center gap-2 font-medium">
            {platform}
            <span
              data-your-system={id}
              className="rounded-full bg-accent/12 px-2 py-0.5 text-[11px] font-medium text-accent"
            >
              Your system
            </span>
          </h3>
          <p className="mt-0.5 text-sm text-muted-foreground">{description}</p>
        </div>
      </div>
      <div className="flex flex-wrap gap-2 sm:justify-end">
        {formats.length === 0 ? (
          <p className="text-sm text-muted-foreground">Not available in this release</p>
        ) : (
          formats.map((f) => (
            <a
              key={f.url}
              href={f.url}
              className="btn btn-secondary btn-sm pointer-coarse:h-11"
              aria-label={`${f.label} for ${platform}`}
            >
              <DownloadIcon className="size-4 text-muted-foreground" />
              {f.label}
            </a>
          ))
        )}
      </div>
    </div>
  )
}
