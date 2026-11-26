import { mount, type Component } from 'svelte'
import './app.css'
import { shopSlug } from './lib/site'
import { startLang } from './lib/i18n.svelte'
import { desktopFrame } from './lib/desktop'

// A shopping link is a site built in AnnexOne Desktop, served by the API at /w/<token>/: an old /s/<token> link goes there.
const oldShop = /^\/s\/([^/]+)/.exec(location.pathname)
if (oldShop) location.replace(`/w/${oldShop[1]}/`)
// A customer opening a link loads only its pages: /c a customer link, /t an order, /help customer care, /pay a payment link.
// AnnexMart is inside the app, for businesses signed in.
const isPublic = !!shopSlug || /^\/(s|c|t|help|pay)(\/|$)/.test(location.pathname)
const root: Promise<{ default: Component }> = isPublic ? import('./lib/components/public/Public.svelte') : import('./App.svelte')

// Hindi or Gujarati, when this device chose one: its words load alongside the page, before the page first draws.
export default Promise.all([root, startLang()]).then(([page]) => mount(page.default, { target: document.getElementById('app')! }))

// In AnnexOne Desktop 1.7 and later the window has no Windows frame: its title bar (close, minimize, maximize) is drawn over
// whichever page is open, the workspace or a customer's link alike, so the window can always be moved and closed.
if (desktopFrame) void import('./lib/components/DesktopFrame.svelte').then(bar => mount(bar.default, { target: document.body }))
