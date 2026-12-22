export interface ReleaseInfo {
  version: string
  publishedAt: string
  htmlUrl: string
  assets: {
    /** `Mdow-<version>-macOS-Apple-Silicon.zip` */
    mac: string | null
    /** `Mdow-<version>-Windows-x64-Setup.exe` */
    windows: string | null
    /** `Mdow-<version>-Linux-x64.AppImage` */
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
// The names in release.yml come first, then the ones before 2.1.
const MAC = [
  /^mdow-\d+\.\d+\.\d+-macos-apple-silicon\.zip$/,
  /^mdow-\d+\.\d+\.\d+\.zip$/,
  /^mdow-rune-\d+\.\d+\.\d+\.zip$/,
]
const WINDOWS = [/^mdow-\d+\.\d+\.\d+-windows-x64-setup\.exe$/]
const LINUX = [/^mdow-\d+\.\d+\.\d+-linux-x64\.appimage$/, /^mdow-\d+\.\d+\.\d+-x86_64\.appimage$/]

export function parseRelease(release: GhRelease): ReleaseInfo | null {
  if (!release?.assets?.length) return null

  const url = (names: RegExp[]) => {
    for (const name of names) {
      const asset = release.assets.find((a) => name.test(a.name.toLowerCase()))
      if (asset) return asset.browser_download_url
    }
    return null
  }
  return {
    version: release.tag_name.replace(/^v/, ''),
    publishedAt: release.published_at,
    htmlUrl: release.html_url,
    assets: { mac: url(MAC), windows: url(WINDOWS), appImage: url(LINUX) },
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
