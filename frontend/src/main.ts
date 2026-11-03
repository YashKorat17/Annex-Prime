import { mount, type Component } from 'svelte'
import './app.css'

// A customer opening a link loads only its pages: /s a shopping link, /c a customer link, /t an order, /help customer care.
const isPublic = /^\/(s|c|t|help)(\/|$)/.test(location.pathname)
const root: Promise<{ default: Component }> = isPublic ? import('./lib/components/public/Public.svelte') : import('./App.svelte')

export default root.then(page => mount(page.default, { target: document.getElementById('app')! }))
