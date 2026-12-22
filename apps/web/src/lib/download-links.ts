export type PlatformId = 'mac' | 'windows' | 'linux'

export const PLATFORM_SCRIPT = `(function(){try{var n=navigator,u=n.userAgent,m=/Macintosh/.test(u);var p=/iPhone|iPad|iPod|Android/.test(u)||(m&&n.maxTouchPoints>1)?'mobile':m?'mac':/Windows/.test(u)?'windows':/Linux/.test(u)?'linux':'';if(p)document.documentElement.dataset.platform=p}catch(e){}})()`
