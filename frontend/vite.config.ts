import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig, type Plugin } from 'vite'
import tailwindcss from '@tailwindcss/vite'
import { readFileSync } from 'node:fs'
import { fileURLToPath, URL } from 'node:url'

// scripts/Start.ps1 sets these so phones get HTTPS, which browsers require before allowing the camera.
// ANNEX_API points the /api proxy at another API address; STATS_API points GET /api/ai* at the Rust stats service.
const {
  ANNEX_TLS_CERT: cert,
  ANNEX_TLS_KEY: key,
  ANNEX_API: apiTarget = 'http://127.0.0.1:8080',
  STATS_API: statsTarget = 'http://127.0.0.1:8081',
} = process.env
// The app's version: the VERSION file at the project's root, which the API reads too.
const version = readFileSync(new URL('../VERSION', import.meta.url), 'utf8').trim()

// The master console (master.<DOMAIN>, master.localhost in development) is a page of its own, master.html: the API serves it there
// (backend master.go) and Vite does the same here, so the two addresses are two apps on one port.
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

// https://vite.dev/config/
export default defineConfig({
  plugins: [tailwindcss(), svelte(), masterPage()],
  define: { __APP_VERSION__: JSON.stringify(version) },
  resolve: { alias: { $lib: fileURLToPath(new URL('./src/lib', import.meta.url)) } },
  // The project's one .env is in the root; only DOMAIN (shops' own web addresses, <slug>.DOMAIN) reaches the browser.
  envDir: fileURLToPath(new URL('..', import.meta.url)),
  envPrefix: ['VITE_', 'DOMAIN'],
  // strictPort: another port would be a different browser origin, which the API rejects.
  // changeOrigin false keeps the browser's Host, so the API sees a phone on this PC's Wi-Fi IP as the page's own address.
  // Libraries change less often than the app: their own chunk stays cached across app updates.
  // pluginTimings only reports that Svelte compiling takes time, on every build.
  build: { rolldownOptions: { input: { main: fileURLToPath(new URL('./index.html', import.meta.url)), master: fileURLToPath(new URL('./master.html', import.meta.url)) }, checks: { pluginTimings: false }, output: { codeSplitting: { groups: [{ name: 'vendor', test: /node_modules[\\/](svelte|bits-ui|@floating-ui|svelte-sonner|tailwind-variants|mode-watcher|runed|svelte-toolbelt|clsx|tailwind-merge)/ }] } } } },
  server: {
    host: '127.0.0.1',
    strictPort: true,
    https: cert && key ? { cert: readFileSync(cert), key: readFileSync(key) } : undefined,
    proxy: {
      '/api/ai/statistics': { target: statsTarget, changeOrigin: false },
      '/api/ai/forecast': { target: statsTarget, changeOrigin: false },
      '/api/ai/models': { target: statsTarget, changeOrigin: false },
      '/api/ai/works': { target: statsTarget, changeOrigin: false },
      '^/api/ai(?:\\?.*)?$': { target: statsTarget, changeOrigin: false },
      '/api/melting': { target: statsTarget, changeOrigin: false },
      '/api/storage': { target: statsTarget, changeOrigin: false },
      '/api/public/storage': { target: statsTarget, changeOrigin: false },
      '/api/planner': { target: statsTarget, changeOrigin: false },
      '/api/reminders': { target: statsTarget, changeOrigin: false },
      '^/api/records/(works|employees)(?:/[^/?]+)?(?:\\?.*)?$': { target: statsTarget, changeOrigin: false },
      '^/api/records/employees/[^/]+/costs(?:\\?.*)?$': { target: statsTarget, changeOrigin: false },
      '/api': { target: apiTarget, changeOrigin: false },
    },
  },
})
