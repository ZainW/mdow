import { RELEASES_URL } from './site'

export type PlatformId = 'mac' | 'windows' | 'linux'

export const PLATFORM_SCRIPT = `(function(){try{var n=navigator,u=n.userAgent,m=/Macintosh/.test(u);var p=/iPhone|iPad|iPod|Android/.test(u)||(m&&n.maxTouchPoints>1)?'mobile':m?'mac':/Windows/.test(u)?'windows':/Linux/.test(u)?'linux':'';if(p)document.documentElement.dataset.platform=p}catch(e){}})()`

export const SYSTEMS: { id: PlatformId; label: string; needs: string }[] = [
  { id: 'mac', label: 'macOS', needs: 'Apple Silicon, macOS 15 or newer' },
  { id: 'windows', label: 'Windows', needs: '64-bit Windows 10 or 11' },
  { id: 'linux', label: 'Linux', needs: 'x64, glibc 2.39 or newer' },
]

/** The names .github/workflows/release.yml gives the files. */
const FILES: Record<PlatformId, (version: string) => string> = {
  mac: (version) => `Mdow-${version}-macOS-Apple-Silicon.zip`,
  windows: (version) => `Mdow-${version}-Windows-x64-Setup.exe`,
  linux: (version) => `Mdow-${version}-Linux-x64.AppImage`,
}

/** The file itself, so following it starts the download. */
export function downloadUrl(version: string, id: PlatformId): string {
  return `${RELEASES_URL}/download/v${version}/${FILES[id](version)}`
}
