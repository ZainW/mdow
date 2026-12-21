export type PlatformId = 'mac' | 'linux'

/**
 * Runs in the `<head>`, so the right download shows on first paint whatever page the cache
 * holds. Sets `data-platform` on `<html>` to `mac`, `linux`, or `mobile` for phones and
 * tablets, which can't run Mdow; other systems get none. The `data-for` rules in `app.css`
 * then pick one of the variants the page renders.
 */
export const PLATFORM_SCRIPT = `(function(){try{var n=navigator,u=n.userAgent,m=/Macintosh/.test(u);var p=/iPhone|iPad|iPod|Android/.test(u)||(m&&n.maxTouchPoints>1)?'mobile':m?'mac':/Linux/.test(u)?'linux':'';if(p)document.documentElement.dataset.platform=p}catch(e){}})()`
