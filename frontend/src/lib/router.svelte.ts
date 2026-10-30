// Path routing with the History API: /customers, /customers/new, /customers/<id>, /customers/<id>/edit.
export const route = $state({ path: location.pathname, query: new URLSearchParams(location.search) });
function sync() { route.path = location.pathname; route.query = new URLSearchParams(location.search); }
export function go(to: string, replace = false) {
 if (to !== location.pathname + location.search) history[replace ? 'replaceState' : 'pushState'](null, '', to);
 sync();
 if (!replace) scrollTo(0, 0);
}
addEventListener('popstate', sync);
// Same-origin links change the page without reloading; new tabs, downloads and /api links behave normally.
document.addEventListener('click', e => {
 const a = (e.target as Element).closest?.('a');
 if (!a || e.defaultPrevented || e.button || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || a.target || a.hasAttribute('download')) return;
 const url = new URL(a.href, location.href);
 if (url.origin !== location.origin || url.pathname.startsWith('/api/')) return;
 e.preventDefault();
 go(url.pathname + url.search);
});
// Links saved before path routing used the hash: #invoices/new.
if (location.hash.length > 1 && location.pathname === '/') go('/' + location.hash.slice(1).replace(/^commodities/, 'metal-stock'), true);
