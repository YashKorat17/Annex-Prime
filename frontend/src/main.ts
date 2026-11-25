import { mount, type Component } from 'svelte'
import './app.css'
import { onMart, shopSlug } from './lib/site'
import { startLang } from './lib/i18n.svelte'
import { desktopFrame } from './lib/desktop'

// A customer opening a link loads only its pages: /s a shopping link, /c a customer link, /t an order, /help customer care,
// /m public AnnexMart profiles, and every page of a shop's own web address.
// /m is public AnnexMart: anyone sees a business's profile, signed in or not; AnnexMart's own address is all of it. /pay a payment link.
const isPublic = !!shopSlug || onMart || /^\/(s|c|t|help|m|pay)(\/|$)/.test(location.pathname)
const root: Promise<{ default: Component }> = isPublic ? import('./lib/components/public/Public.svelte') : import('./App.svelte')

// Hindi or Gujarati, when this device chose one: its words load alongside the page, before the page first draws.
export default Promise.all([root, startLang()]).then(([page]) => mount(page.default, { target: document.getElementById('app')! }))

// In AnnexOne Desktop 1.7 and later the window has no Windows frame: its title bar (close, minimize, maximize) is drawn over
// whichever page is open, the workspace or a customer's link alike, so the window can always be moved and closed.
if (desktopFrame) void import('./lib/components/DesktopFrame.svelte').then(bar => mount(bar.default, { target: document.body }))
