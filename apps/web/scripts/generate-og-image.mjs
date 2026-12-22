// Generate a 1200×630 Open Graph image for social sharing.
// Run: node apps/web/scripts/generate-og-image.mjs

import { chromium } from 'playwright'
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = dirname(fileURLToPath(import.meta.url))
const outPath = join(__dirname, '../public/og-image.png')
const b64 = (path) => readFileSync(join(__dirname, path)).toString('base64')

const archivo = b64('../src/assets/fonts/Archivo-Variable.woff2')
const SHEETS = [
  { id: 'rfc-0042', x: 790, y: 120, r: -9 },
  { id: 'todo', x: 985, y: -60, r: 9 },
  { id: 'lasagne', x: 665, y: 360, r: 7 },
  { id: 'postmortem', x: 960, y: 270, r: -6 },
  { id: 'plan', x: 830, y: 50, r: 3 },
]

const html = `<!DOCTYPE html>
<html>
<head>
  <meta charset="utf-8" />
  <style>
    @font-face { font-family: Archivo; src: url(data:font/woff2;base64,${archivo}); font-weight: 100 900; font-stretch: 62% 125%; }
    * { margin: 0; padding: 0; box-sizing: border-box; }
    body { position: relative; width: 1200px; height: 630px; overflow: hidden; background: #ffcf24; color: #161410; font-family: Archivo, sans-serif; }
    h1 { position: absolute; left: 48px; top: 44px; font-size: 112px; font-weight: 900; font-stretch: 125%; line-height: 0.88; letter-spacing: -0.045em; }
    p { position: absolute; left: 52px; bottom: 48px; width: 500px; font-size: 32px; font-weight: 600; line-height: 1.25; }
    p strong { display: block; font-size: 44px; font-weight: 900; font-stretch: 125%; letter-spacing: -0.04em; }
    img { position: absolute; width: 370px; box-shadow: 0 0 0 1px rgb(22 20 16 / 0.12), 0 18px 28px -12px rgb(80 55 0 / 0.45); }
  </style>
</head>
<body>
  <h1>Somebody<br />has to read<br />all this</h1>
  <p><strong>Mdow</strong>A native markdown reader for Mac, Windows and Linux</p>
  ${SHEETS.map(({ id, x, y, r }) => `<img src="data:image/webp;base64,${b64(`../src/assets/landing/sheet-${id}.webp`)}" style="left:${x}px;top:${y}px;rotate:${r}deg" alt="" />`).join('\n  ')}
</body>
</html>`

const browser = await chromium.launch()
const page = await browser.newPage({ viewport: { width: 1200, height: 630 }, deviceScaleFactor: 1 })
await page.setContent(html, { waitUntil: 'networkidle' })
await page.evaluate(() => document.fonts.ready)
await page.screenshot({ path: outPath, type: 'png' })
await browser.close()

console.log(`OG image saved to ${outPath}`)
