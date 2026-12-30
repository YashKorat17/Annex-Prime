import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig, type Plugin } from 'vite'
import tailwindcss from '@tailwindcss/vite'
import { readFileSync } from 'node:fs'
import { readdir, readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { fileURLToPath, URL } from 'node:url'
import { promisify } from 'node:util'
import { brotliCompress, constants } from 'node:zlib'

// ANNEX_TLS_CERT and ANNEX_TLS_KEY give phones on the network HTTPS, which browsers require before allowing the camera.
// ANNEX_API points the /api proxy at another API address.
const {
  ANNEX_TLS_CERT: cert,
  ANNEX_TLS_KEY: key,
  ANNEX_API: apiTarget = 'http://127.0.0.1:8080',
} = process.env
// The app's version: the VERSION file at the project's root, which the API reads too.
const version = readFileSync(new URL('../VERSION', import.meta.url), 'utf8').trim()

// The master console (MASTER_HOST, master.localhost in development) is a page of its own, master.html: the API serves it there
// (backend statics.rs) and Vite does the same here, so the two addresses are two apps on one port.
const masterPage = (): Plugin => ({
  name: 'annex-master-page',
  configureServer(server) {
    server.middlewares.use((req, _res, next) => {
      const host = (req.headers.host ?? '').split(':')[0].toLowerCase()
      const url = req.url ?? '/'
      const isPage = req.method === 'GET' && !url.startsWith('/api/') && !url.startsWith('/@') && !url.startsWith('/src/') && !url.startsWith('/node_modules/') && !/\.[a-z0-9]+(\?|$)/i.test(url.split('?')[0])
      if (host.startsWith('master.') && isPage) req.url = '/master.html'
      else if (!host.startsWith('master.') && url.split('?')[0] === '/master.html') req.url = '/'
      next()
    })
  },
})

// A Brotli copy beside every text file of the build (app.js.br), made once here at the strongest setting, which is far too
// slow to do for each visitor: an eighth smaller than gzip. The server gives it to the browsers that take it (backend statics.rs).
const brotliCopies = (): Plugin => ({
  name: 'annex-brotli',
  apply: 'build',
  async writeBundle({ dir }) {
    if (!dir) return
    const squeeze = promisify(brotliCompress)
    const files = (await readdir(dir, { recursive: true })).filter((f) => /\.(html|m?js|css|svg|json|wasm|txt|xml|ttf)$/.test(f))
    await Promise.all(files.map(async (f) => {
      const raw = await readFile(join(dir, f))
      if (raw.length < 512) return
      const small = await squeeze(raw, { params: { [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_SIZE_HINT]: raw.length } })
      if (small.length < raw.length) await writeFile(join(dir, `${f}.br`), small)
    }))
  },
})

// The STEP reader (occt-import-js) asks for these modules of Node's where it runs in Node, and never in a browser: they are
// empty here, so the build has nothing to warn of.
const noNode = (): Plugin => ({
  name: 'annex-no-node',
  enforce: 'pre',
  resolveId: (id, importer) => (/^(fs|path|crypto)$/.test(id) && importer?.includes('occt-import-js') ? '\0annex-no-node' : undefined),
  load: (id) => (id === '\0annex-no-node' ? 'export default {}' : undefined),
})

// https://vite.dev/config/
export default defineConfig({
  plugins: [tailwindcss(), svelte(), masterPage(), brotliCopies()],
  define: { __APP_VERSION__: JSON.stringify(version) },
  resolve: { alias: { $lib: fileURLToPath(new URL('./src/lib', import.meta.url)) } },
  // The worker that reads CAD files loads its readers when a file needs them, which takes modules.
  worker: { format: 'es', plugins: () => [noNode()] },
  // The project's one .env is in the root; only DOMAIN (shops' own web addresses, <slug>.DOMAIN) and MASTER_HOST (the link to the
  // master console, which the root account alone is shown) reach the browser.
  envDir: fileURLToPath(new URL('..', import.meta.url)),
  envPrefix: ['VITE_', 'DOMAIN', 'MASTER_HOST'],
  // strictPort: another port would be a different browser origin, which the API rejects.
  // changeOrigin false keeps the browser's Host, so the API sees a phone on this PC's Wi-Fi IP as the page's own address.
  // Libraries change less often than the app: their own chunk stays cached across app updates.
  // Icons are one chunk too: each was a file of its own, some sixty of them before the first page could draw.
  // pluginTimings only reports that Svelte compiling takes time, on every build.
  build: { rolldownOptions: { input: { main: fileURLToPath(new URL('./index.html', import.meta.url)), master: fileURLToPath(new URL('./master.html', import.meta.url)) }, checks: { pluginTimings: false }, output: { codeSplitting: { groups: [{ name: 'vendor', test: /node_modules[\\/](svelte|bits-ui|@floating-ui|svelte-sonner|tailwind-variants|mode-watcher|runed|svelte-toolbelt|clsx|tailwind-merge)/ }, { name: 'icons', test: /node_modules[\\/]@lucide[\\/]svelte/ }] } } } },
  server: {
    host: '127.0.0.1',
    strictPort: true,
    https: cert && key ? { cert: readFileSync(cert), key: readFileSync(key) } : undefined,
    proxy: {
      '/api': { target: apiTarget, changeOrigin: false },
    },
  },
})
