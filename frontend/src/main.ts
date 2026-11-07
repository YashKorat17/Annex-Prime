import { mount, type Component } from 'svelte'
import './app.css'
import { shopSlug } from './lib/site'

// A customer opening a link loads only its pages: /s a shopping link, /c a customer link, /t an order, /help customer care,
// /live a live show invite, and every page of a shop's own web address.
const isPublic = !!shopSlug || /^\/(s|c|t|help|live)(\/|$)/.test(location.pathname)
const root: Promise<{ default: Component }> = isPublic ? import('./lib/components/public/Public.svelte') : import('./App.svelte')

export default root.then(page => mount(page.default, { target: document.getElementById('app')! }))
