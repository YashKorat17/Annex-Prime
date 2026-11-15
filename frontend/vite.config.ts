import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vite'
import tailwindcss from '@tailwindcss/vite'
import { readFileSync } from 'node:fs'
import { fileURLToPath, URL } from 'node:url'

// scripts/Start.ps1 sets these so phones get HTTPS, which browsers require before allowing the camera.
// ANNEX_API points the /api proxy at another API address, e.g. a second copy on 8081.
const { ANNEX_TLS_CERT: cert, ANNEX_TLS_KEY: key, ANNEX_API: apiTarget = 'http://127.0.0.1:8080' } = process.env
// The app's version: the VERSION file at the project's root, which the API reads too.
const version = readFileSync(new URL('../VERSION', import.meta.url), 'utf8').trim()

// https://vite.dev/config/
export default defineConfig({
  plugins: [tailwindcss(), svelte()],
  define: { __APP_VERSION__: JSON.stringify(version) },
  resolve: { alias: { $lib: fileURLToPath(new URL('./src/lib', import.meta.url)) } },
  // The project's one .env is in the root; only DOMAIN (shops' own web addresses, <slug>.DOMAIN) reaches the browser.
  envDir: fileURLToPath(new URL('..', import.meta.url)),
  envPrefix: ['VITE_', 'DOMAIN'],
  // strictPort: another port would be a different browser origin, which the API rejects.
  // changeOrigin false keeps the browser's Host, so the API sees a phone on this PC's Wi-Fi IP as the page's own address.
  // Libraries change less often than the app: their own chunk stays cached across app updates.
  // pluginTimings only reports that Svelte compiling takes time, on every build.
  build: { rolldownOptions: { checks: { pluginTimings: false }, output: { codeSplitting: { groups: [{ name: 'vendor', test: /node_modules[\\/](svelte|bits-ui|@lucide|@floating-ui|svelte-sonner|qrcode|tailwind-merge|tailwind-variants|clsx|mode-watcher|runed|svelte-toolbelt)/ }] } } } },
  server: { host: '127.0.0.1', strictPort: true, https: cert && key ? { cert: readFileSync(cert), key: readFileSync(key) } : undefined, proxy: { '/api': { target: apiTarget, changeOrigin: false } } },
})
