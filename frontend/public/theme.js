// Night mode before the first paint, so a dark page never flashes white: lib/theme.svelte.ts keeps it in step after.
// A separate file, not inline: the page's Content-Security-Policy runs scripts from this site only.
try { var t = localStorage.getItem('annex:theme'); if (t === 'dark' || (t === 'system' && matchMedia('(prefers-color-scheme: dark)').matches)) { document.documentElement.classList.add('dark'); document.querySelector('meta[name="theme-color"]').setAttribute('content', '#0a0a0a'); } } catch (e) { /* no storage: light */ }
