/// <reference types="vite/client" />
import { useEffect, useRef, useState, type ReactNode } from 'react'
import {
  Outlet,
  createRootRoute,
  HeadContent,
  Scripts,
  isNotFound,
  useRouterState,
} from '@tanstack/react-router'
import appCss from '~/styles/app.css?url'
import archivoFont from '~/assets/fonts/Archivo-Variable.woff2?url'
import { THEME_COLOR_SCRIPT } from '~/hooks/use-theme'
import { PLATFORM_SCRIPT } from '~/lib/download-links'
import { seo, SITE_DESCRIPTION, SITE_TITLE } from '~/lib/seo'
import { NotFound } from '~/components/not-found'
import { SiteHeader } from '~/components/site-header'
import { SiteFooter } from '~/components/site-footer'

const THEME_SCRIPT = `(function(){try{var t=localStorage.getItem('theme');var d=t==='dark'||(!t&&matchMedia('(prefers-color-scheme:dark)').matches);if(d)document.documentElement.classList.add('dark')}catch(e){}})()`

export const Route = createRootRoute({
  head: ({ match, matches }) => ({
    meta: [
      { charSet: 'utf-8' },
      {
        name: 'viewport',
        content:
          'width=device-width, initial-scale=1, viewport-fit=cover, interactive-widget=resizes-content',
      },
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
      {
        rel: 'preload',
        as: 'font',
        type: 'font/woff2',
        href: archivoFont,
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
      <body className="flex min-h-dvh flex-col font-sans">
        <a
          href="#main"
          className="sr-only z-modal bg-primary text-base font-bold text-primary-foreground focus:not-sr-only focus:fixed focus:left-4 focus:top-[max(1rem,env(safe-area-inset-top))] focus:px-4 focus:py-3"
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
