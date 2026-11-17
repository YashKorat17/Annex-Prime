import { mount, type Component } from 'svelte'
import './app.css'
import { shopSlug } from './lib/site'
import { startLang } from './lib/i18n.svelte'

// A customer opening a link loads only its pages: /s a shopping link, /c a customer link, /t an order, /help customer care,
// and every page of a shop's own web address.
const isPublic = !!shopSlug || /^\/(s|c|t|help)(\/|$)/.test(location.pathname)
const root: Promise<{ default: Component }> = isPublic ? import('./lib/components/public/Public.svelte') : import('./App.svelte')

// Hindi or Gujarati, when this device chose one: its words load alongside the page, before the page first draws.
export default Promise.all([root, startLang()]).then(([page]) => mount(page.default, { target: document.getElementById('app')! }))
