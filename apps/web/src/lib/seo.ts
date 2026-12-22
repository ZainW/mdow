export const SITE_URL = 'https://mdow.wania.app'
export const SITE_TITLE = 'Mdow: a native markdown reader for Mac, Windows and Linux'
export const SITE_DESCRIPTION =
  'Read markdown in a native app for Mac, Windows and Linux. Mermaid, math and code drawn on the GPU, with no Electron. Free and open source.'

const IMAGE_ALT = '“Somebody has to read all this”, beside a pile of documents drawn by Mdow'

export function absoluteUrl(path: string) {
  return new URL(path, SITE_URL).toString()
}

export function canonical(path: string) {
  return { rel: 'canonical', href: absoluteUrl(path) }
}

export function jsonLd(data: Record<string, unknown>) {
  return JSON.stringify(data).replace(/</g, '\\u003C')
}

export function seo({
  title,
  description,
  path = '/',
}: {
  title: string
  description: string
  path?: string
}) {
  const imageUrl = absoluteUrl('/og-image.png')

  const tags = [
    { title },
    { name: 'description', content: description },
    { property: 'og:type', content: 'website' },
    { property: 'og:site_name', content: 'Mdow' },
    { property: 'og:title', content: title },
    { property: 'og:description', content: description },
    { property: 'og:url', content: absoluteUrl(path) },
    { property: 'og:image', content: imageUrl },
    { property: 'og:image:width', content: '1200' },
    { property: 'og:image:height', content: '630' },
    { property: 'og:image:alt', content: IMAGE_ALT },
    { name: 'twitter:card', content: 'summary_large_image' },
    { name: 'twitter:title', content: title },
    { name: 'twitter:description', content: description },
    { name: 'twitter:image', content: imageUrl },
    { name: 'twitter:image:alt', content: IMAGE_ALT },
  ]

  return tags
}
