import type { ReactNode } from 'react'
import { Link } from '@tanstack/react-router'
import { formatShortcut, useModKey } from '~/hooks/use-mod-key'
import { cn } from '~/lib/utils'
import { ArrowRightIcon } from '../icons'
import {
  CodeMock,
  CompanionMock,
  DiagramMock,
  LiveReloadMock,
  MathMock,
  PaletteMock,
  TreeMock,
} from './mocks'

const EXTRAS = [
  'Tabs, more windows and side-by-side split view',
  'Find in document, with every match counted',
  'Tables, task lists, alerts and footnotes',
  'Back and forward through the links you follow',
  'Your last session’s tabs come back on launch',
  'Print and export real-text PDFs on the Mac',
]

export function LandingFeatures() {
  const modKey = useModKey() || '⌘'

  return (
    <section id="features" className="pb-10 pt-20 md:pb-14 md:pt-28">
      <div className="mx-auto max-w-6xl px-5 sm:px-6">
        <div className="max-w-2xl">
          <h2 className="font-display text-4xl leading-[1.15] sm:text-5xl sm:leading-[1.08]">
            Everything a reader needs.
          </h2>
        </div>

        <div className="mt-14 grid gap-4 md:grid-cols-2 lg:grid-cols-6">
          <FeatureCard
            className="md:col-span-2 lg:col-span-4"
            title="Ask your documents"
            description={
              <>
                Chat about the open file, its folder, or anything you{' '}
                <code className="font-mono text-[0.85em] text-foreground">@</code>-mention, with
                Claude Code, Codex, Cursor or OpenCode. Each answer lists the files it read, and any
                edit an agent suggests comes back as a diff for you to accept or decline.
              </>
            }
            link={{ label: 'How the companion works', slug: 'ai-companion' }}
          >
            <CompanionMock />
          </FeatureCard>
          <FeatureCard
            className="lg:col-span-2"
            title="Folders and outlines"
            description="Browse a project as a tree. The outline follows along as you read."
          >
            <TreeMock />
          </FeatureCard>
          <FeatureCard
            className="lg:col-span-2"
            title="Math"
            description="LaTeX, in blocks or in a sentence, set on the same baseline as the words around it."
          >
            <MathMock />
          </FeatureCard>
          <FeatureCard
            className="lg:col-span-2"
            title="Code in colour"
            description="Syntax colours for about 80 languages, a label on each block and a copy button on hover."
          >
            <CodeMock />
          </FeatureCard>
          <FeatureCard
            className="lg:col-span-2"
            title="Mermaid, inline"
            description="Flowcharts, sequence, class and state diagrams, gantt charts, mindmaps and more, drawn in your theme’s colours."
          >
            <DiagramMock />
          </FeatureCard>
          <FeatureCard
            className="lg:col-span-3"
            title="Keyboard first"
            description={`Quick Open (${formatShortcut(modKey, 'K')}) finds any heading, file or command. Every shortcut is one ${formatShortcut(modKey, '/')} away.`}
            link={{ label: 'All shortcuts', slug: 'shortcuts' }}
          >
            <PaletteMock modKey={modKey} />
          </FeatureCard>
          <FeatureCard
            className="md:col-span-2 lg:col-span-3"
            title="Live as you save"
            description="Mdow watches your files. Save in your editor and the page updates where you left off."
          >
            <LiveReloadMock />
          </FeatureCard>
        </div>

        <ul className="mt-12 grid gap-x-8 gap-y-3 border-t border-border-subtle pt-10 text-[15px] sm:grid-cols-2 lg:grid-cols-3">
          {EXTRAS.map((item) => (
            <li key={item} className="text-muted-foreground">
              {item}
            </li>
          ))}
        </ul>
      </div>
    </section>
  )
}

function FeatureCard({
  title,
  description,
  link,
  className,
  children,
}: {
  title: string
  description: ReactNode
  link?: { label: string; slug: string }
  className?: string
  children: ReactNode
}) {
  return (
    <article
      className={cn(
        'surface-card row-span-2 grid grid-rows-subgrid gap-y-0 overflow-hidden rounded-2xl',
        className,
      )}
    >
      <div className="flex items-center bg-surface/60 px-6 py-8 sm:px-8 dark:bg-background/40">
        <div className="w-full">{children}</div>
      </div>
      <div className="border-t border-border-subtle px-6 py-5 sm:px-8">
        <h3 className="font-semibold tracking-[-0.01em]">{title}</h3>
        <p className="mt-1.5 max-w-[34rem] text-[15px] leading-relaxed text-muted-foreground">
          {description}
        </p>
        {link && (
          <Link
            to="/docs/$"
            params={{ _splat: link.slug }}
            className="group link-underline relative mt-3 inline-flex items-center gap-1.5 text-sm font-medium text-foreground before:absolute before:-inset-x-2 before:-inset-y-3 active:text-muted-foreground"
          >
            {link.label}
            <ArrowRightIcon className="size-3.5 transition-transform duration-200 ease-out group-hover:translate-x-0.5 motion-reduce:group-hover:translate-x-0" />
          </Link>
        )}
      </div>
    </article>
  )
}
