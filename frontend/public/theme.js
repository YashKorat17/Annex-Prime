// Night mode before the first paint, so a dark page never flashes white: lib/theme.svelte.ts keeps it in step after.
// A separate file, not inline: the page's Content-Security-Policy runs scripts from this site only.
try { var t = localStorage.getItem('annex:theme'); if (t === 'dark' || (t === 'system' && matchMedia('(prefers-color-scheme: dark)').matches)) { document.documentElement.classList.add('dark'); document.querySelector('meta[name="theme-color"]').setAttribute('content', '#0a0a0a'); } } catch (e) { /* no storage: light */ }
// Which outline index.html shows until the page is there (lib/boot.ts): that of a link's page, or the workspace's for someone
// signed in on this device, its sidebar as narrow as it was left. Every other page opens as it is.
try { var p = location.pathname, h = document.documentElement; if (/^\/catalog\/./.test(p)) h.dataset.boot = 'link'; else if (localStorage.getItem('anx_signed') === '1' && !/^\/(s|w|c|t|help|share|login|register)(\/|$)/.test(p)) { h.dataset.boot = 'app'; if (localStorage.getItem('annexprime-sidebar') === 'collapsed') h.dataset.bootNarrow = ''; } } catch (e) { /* no storage: no outline */ }
