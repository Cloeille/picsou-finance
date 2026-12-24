// Fails when the first load of the production build outgrows its budget. Run after `bun run build`
// (CI's frontend lint job does). The first load is what index.html fetches before the app can
// render: the entry script, the stylesheets and the modules it preloads, gzipped as served. The
// budget leaves room for ordinary growth; raising it is a reviewed change of its own, with the
// reason in the pull request (docs/decisions/2026-12-16-astryx-redesign.md, trade-offs).
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { gzipSync } from 'node:zlib'

// Measured on the Astryx foundation (2026-12-16): 415 kB of JS, 82 kB of CSS. Astryx's prebuilt
// stylesheet holds every component (+58 kB), and its root Theme ships the runtime theme compiler
// even for a compiled theme (+63 kB of JS with the ICU parser and the French catalog).
// Raised once for the redesign's lots (2026-12-17), measured on each of them: the first Astryx
// button adds 60 kB of JS (each button carries its tooltip, with the layer and positioning code),
// the app frame (AppShell, its drawer and menus) 104 kB, the pages 44 kB, ending at 622 kB of JS
// and 81 kB of CSS. One chunk for the first load (2026-12-24) compresses better than 145 small ones
// and brings the JS down to 559 kB in CI, where this runs; the same files measure up to 8 kB more on
// other machines. The JS budget keeps 18 kB of room above CI's figure; it comes down again with the
// cuts the ADR lists.
const BUDGET_KB = { js: 577, css: 90 }
// The first load is the bundler's runtime, the `initial` chunk and its stylesheet (vite.config.ts,
// codeSplitting). Past this count, the modules it needs are scattered over many requests again.
const BUDGET_FILES = 4

const dist = join(import.meta.dirname, '..', 'dist')
const html = readFileSync(join(dist, 'index.html'), 'utf8')
const assets = [
  ...html.matchAll(/<script[^>]+type="module"[^>]+src="\/([^"]+)"/g),
  ...html.matchAll(/<link[^>]+rel="(?:modulepreload|stylesheet)"[^>]+href="\/([^"]+)"/g),
].map((m) => m[1])
if (!assets.length) throw new Error('No entry asset in dist/index.html: build first.')

const kb = { js: 0, css: 0 }
const files = new Set(assets)
for (const file of files) {
  const kind = file.endsWith('.css') ? 'css' : 'js'
  const size = gzipSync(readFileSync(join(dist, file)), { level: 9 }).length / 1024
  kb[kind] += size
  console.log(`${size.toFixed(1).padStart(7)} kB  ${file}`)
}
let over = files.size > BUDGET_FILES
const count = `${files.size} files of ${BUDGET_FILES}`
if (over) console.error(`Over budget, ${count}`)
else console.log(count)
for (const kind of ['js', 'css']) {
  const line = `${kind}: ${kb[kind].toFixed(1)} kB gzip of ${BUDGET_KB[kind]} kB`
  if (kb[kind] > BUDGET_KB[kind]) {
    over = true
    console.error(`Over budget, ${line}`)
  } else console.log(line)
}
process.exit(over ? 1 : 0)
