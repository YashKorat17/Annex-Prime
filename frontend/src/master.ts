import { mount } from 'svelte'
import './app.css'
import { startLang } from './lib/i18n.svelte'
import Master from './lib/components/master/Master.svelte'

// The master console (master.<DOMAIN>): the root account's own page, served by the API from master.html on that address alone.
export default startLang().then(() => mount(Master, { target: document.getElementById('app')! }))
