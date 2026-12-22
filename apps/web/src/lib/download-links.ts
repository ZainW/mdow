import type { ReleaseInfo } from './github-releases'

export type PlatformId = 'mac' | 'windows' | 'linux'

export const PLATFORM_SCRIPT = `(function(){try{var n=navigator,u=n.userAgent,m=/Macintosh/.test(u);var p=/iPhone|iPad|iPod|Android/.test(u)||(m&&n.maxTouchPoints>1)?'mobile':m?'mac':/Windows/.test(u)?'windows':/Linux/.test(u)?'linux':'';if(p)document.documentElement.dataset.platform=p}catch(e){}})()`

export const SYSTEMS: { id: PlatformId; label: string; needs: string }[] = [
  { id: 'mac', label: 'macOS', needs: 'Apple Silicon, macOS 15 or newer' },
  { id: 'windows', label: 'Windows', needs: '64-bit Windows 10 or 11' },
  { id: 'linux', label: 'Linux', needs: 'x64, glibc 2.39 or newer' },
]

export function assetFor(release: ReleaseInfo | null, id: PlatformId): string | null {
  if (!release) return null
  return {
    mac: release.assets.mac,
    windows: release.assets.windows,
    linux: release.assets.appImage,
  }[id]
}
