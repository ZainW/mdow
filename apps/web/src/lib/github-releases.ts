export interface ReleaseInfo {
  version: string
  publishedAt: string
  htmlUrl: string
  assets: {
    /** The Mac app's zip. */
    mac: string | null
    /** Mdow for Linux, the same app: `Mdow-<version>-x86_64.AppImage`. */
    appImage: string | null
  }
}

interface GhAsset {
  name: string
  browser_download_url: string
}

interface GhRelease {
  tag_name: string
  name?: string
  published_at: string
  html_url: string
  assets: GhAsset[]
}

const REPO = 'ZainW/mdow'
const MAC_ZIP = /^mdow-\d+\.\d+\.\d+(-[0-9a-z.]+)?\.zip$/
const MAC_ZIP_BEFORE_2_0 = /^mdow-rune-\d+\.\d+\.\d+(-[0-9a-z.]+)?\.zip$/
const LINUX_APPIMAGE = /^mdow-\d+\.\d+\.\d+(-[0-9a-z.]+)?-x86_64\.appimage$/

export function parseRelease(release: GhRelease): ReleaseInfo | null {
  if (!release?.assets?.length) return null

  const url = (name: RegExp) =>
    release.assets.find((asset) => name.test(asset.name.toLowerCase()))?.browser_download_url ??
    null
  return {
    version: release.tag_name.replace(/^v/, ''),
    publishedAt: release.published_at,
    htmlUrl: release.html_url,
    assets: { mac: url(MAC_ZIP) ?? url(MAC_ZIP_BEFORE_2_0), appImage: url(LINUX_APPIMAGE) },
  }
}

export async function fetchLatestRelease(): Promise<ReleaseInfo | null> {
  try {
    const res = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, {
      headers: {
        Accept: 'application/vnd.github+json',
        'User-Agent': 'mdow-website',
      },
    })
    if (!res.ok) return null
    const json = (await res.json()) as GhRelease
    return parseRelease(json)
  } catch {
    return null
  }
}
