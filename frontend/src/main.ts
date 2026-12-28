import { mount, type Component } from 'svelte'
import './app.css'
import { shopSlug } from './lib/site'
import { startLang } from './lib/i18n.svelte'
// Night mode follows the device's own setting while the page is open, when it is set to.
import './lib/theme.svelte'
import { desktopFrame } from './lib/desktop'
import { askEarly, homeMetalKey, metalKey, sessionHintKey } from './lib/early'

// A customer opening a link loads only its pages: /c a customer link, /t an order, /help customer care, /share a file or folder from Storage, /catalog a brochure.
// /s and /w are old shopping links' pages, which say where shops went (AnnexOne Cloud).
const isPublic = !!shopSlug || /^\/(s|w|c|t|help|share|catalog)(\/|$)/.test(location.pathname)
// Someone signed in on this device: who they are, and Overview's figures when it is the page, are asked for now, while the app's
// code downloads (early.ts). They used to wait for it, each after the other, which made the home page slow to open.
let signed = false, home = ''
try { signed = !isPublic && localStorage.getItem(sessionHintKey) === '1'; home = signed && location.pathname === '/' && localStorage.getItem(homeMetalKey) ? sessionStorage.getItem(metalKey) || localStorage.getItem(homeMetalKey) || '' : '' } catch { /* no storage: the app asks */ }
if (signed) askEarly('/auth/me')
if (home) askEarly(`/overview?metal=${encodeURIComponent(home)}`)
// A link's page asks for its products, and for its own code, beside this one instead of after it: it is opened on a stranger's phone.
const link = isPublic ? /^\/catalog\/([^/]+)/.exec(location.pathname)?.[1] : undefined
if (link) { askEarly(`/public/brochures/${link}`); void import('./lib/components/public/Catalog.svelte').catch(() => { /* Public.svelte says so */ }) }
const root: Promise<{ default: Component }> = isPublic ? import('./lib/components/public/Public.svelte') : import('./App.svelte')

// What the first page draws comes along with the app instead of after it: the workspace's frame and Overview, or the site's
// own page for a visitor. App.svelte asks for the same files, and finds them here.
if (!isPublic) {
  const first = signed
    ? [import('./lib/components/general/Sidebar.svelte'), import('./lib/components/general/Notices.svelte'), import('./lib/components/general/RackAlerts.svelte'), ...(location.pathname === '/' ? [import('./lib/components/general/Dashboard.svelte')] : [])]
    : location.pathname === '/' ? [import('./lib/components/site/Site.svelte')] : []
  void Promise.allSettled(first)
}

// Hindi or Gujarati, when this device chose one: its words load alongside the page, before the page first draws.
export default Promise.all([root, startLang()]).then(([page]) => mount(page.default, { target: document.getElementById('app')! }))

// In AnnexOne Desktop 1.7 and later the window has no Windows frame: its title bar (close, minimize, maximize) is drawn over
// whichever page is open, the workspace or a customer's link alike, so the window can always be moved and closed.
if (desktopFrame) void import('./lib/components/general/DesktopFrame.svelte').then(bar => mount(bar.default, { target: document.body }))
