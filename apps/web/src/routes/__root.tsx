/// <reference types="vite/client" />
import { useEffect, useRef, useState, type ReactNode } from 'react'
import {
  Outlet,
  createRootRoute,
  HeadContent,
  Scripts,
  Link,
  isNotFound,
  useRouterState,
} from '@tanstack/react-router'
import appCss from '~/styles/app.css?url'
import interFont from '~/assets/fonts/InterVariable.woff2?url'
import newsreaderFont from '~/assets/fonts/Newsreader-Variable.woff2?url'
import { btnPrimary, btnSecondary } from '~/lib/button-styles'
import { THEME_COLOR_SCRIPT } from '~/hooks/use-theme'
import { PLATFORM_SCRIPT } from '~/lib/download-links'
import { INTRO_SCRIPT } from '~/lib/intro'
import { seo, SITE_DESCRIPTION, SITE_TITLE } from '~/lib/seo'
import { SiteHeader } from '~/components/site-header'
import { SiteFooter } from '~/components/site-footer'

const THEME_SCRIPT = `(function(){try{var t=localStorage.getItem('theme');var d=t==='dark'||(!t&&matchMedia('(prefers-color-scheme:dark)').matches);if(d)document.documentElement.classList.add('dark')}catch(e){}})()`

export const Route = createRootRoute({
  head: ({ match, matches }) => ({
    meta: [
      { charSet: 'utf-8' },
      { name: 'viewport', content: 'width=device-width, initial-scale=1, viewport-fit=cover' },
      ...seo({
        // The root is the only match for an address no route handles, and carries
        // the error when a loader throws notFound().
        title:
          matches.length === 1 || isNotFound(match.error) ? 'Page not found — Mdow' : SITE_TITLE,
        description: SITE_DESCRIPTION,
      }),
    ],
    links: [
      { rel: 'stylesheet', href: appCss },
      { rel: 'icon', href: '/favicon.ico' },
      { rel: 'icon', type: 'image/png', sizes: '32x32', href: '/favicon-32x32.png' },
      { rel: 'icon', type: 'image/png', sizes: '16x16', href: '/favicon-16x16.png' },
      { rel: 'apple-touch-icon', sizes: '180x180', href: '/apple-touch-icon.png' },
      { rel: 'preload', as: 'font', type: 'font/woff2', href: interFont, crossOrigin: 'anonymous' },
      {
        rel: 'preload',
        as: 'font',
        type: 'font/woff2',
        href: newsreaderFont,
        crossOrigin: 'anonymous',
      },
      {
        rel: 'alternate',
        type: 'application/rss+xml',
        title: 'Mdow Changelog',
        href: '/changelog/rss.xml',
      },
    ],
    scripts: [
      { children: THEME_SCRIPT },
      { children: THEME_COLOR_SCRIPT },
      { children: PLATFORM_SCRIPT },
      { children: INTRO_SCRIPT },
    ],
  }),
  component: RootComponent,
  notFoundComponent: NotFound,
})

function RootComponent() {
  return (
    <RootDocument>
      <Outlet />
    </RootDocument>
  )
}

/** Rendered inside the root component's outlet, so it brings no document of its own. */
function NotFound() {
  return (
    <div className="mx-auto flex min-h-[65vh] max-w-xl flex-col items-center justify-center px-5 py-20 text-center">
      <p className="font-mono text-sm text-muted-foreground">404</p>
      <h1 className="font-display title-page mt-4">This page isn&rsquo;t here.</h1>
      <p className="mt-4 text-lg leading-relaxed text-muted-foreground">
        It may have moved, or the link might be mistyped.
      </p>
      <div className="mt-8 flex flex-col gap-3 sm:flex-row">
        <Link to="/" className={btnPrimary('md')}>
          Back to home
        </Link>
        <Link to="/docs" className={btnSecondary('md')}>
          Browse the docs
        </Link>
      </div>
    </div>
  )
}

/** Reads out the new page's title after a client-side navigation. */
function PageAnnouncer() {
  const pathname = useRouterState({ select: (s) => s.resolvedLocation?.pathname })
  const announced = useRef(pathname)
  const [message, setMessage] = useState('')

  useEffect(() => {
    if (announced.current && announced.current !== pathname) setMessage(document.title)
    announced.current = pathname
  }, [pathname])

  return (
    <p aria-live="polite" className="sr-only">
      {message}
    </p>
  )
}

function RootDocument({ children }: Readonly<{ children: ReactNode }>) {
  return (
    <html lang="en" suppressHydrationWarning>
      <head>
        <HeadContent />
      </head>
      <body className="flex min-h-screen flex-col font-sans">
        <a
          href="#main"
          className="sr-only z-modal rounded-md bg-primary text-sm text-primary-foreground focus:not-sr-only focus:fixed focus:left-4 focus:top-[max(1rem,env(safe-area-inset-top))] focus:px-4 focus:py-2.5"
        >
          Skip to content
        </a>
        <SiteHeader />
        <main id="main" className="flex-1">
          {children}
        </main>
        <SiteFooter />
        <PageAnnouncer />
        <Scripts />
      </body>
    </html>
  )
}
