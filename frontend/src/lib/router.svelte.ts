// Path routing with the History API: /customers, /customers/new, /customers/<id>, /customers/<id>/edit. What each path shows
// is in routes.ts; this moves between them. hash: a place on the page (/#features), scrolled to once the page has drawn.
import { desktop } from './desktop';
import { shopSlug } from './site';
export const route = $state({ path: location.pathname, query: new URLSearchParams(location.search), hash: location.hash });
export const navHistory = $state<string[]>([location.pathname + location.search + location.hash]);
function sync() { route.path = location.pathname; route.query = new URLSearchParams(location.search); route.hash = location.hash; }
export const canGoBack = () => navHistory.length > 1;
// Back returns to a page as it was left: each address keeps how far it was scrolled, put back once the page has drawn
// (its lists come from memory or the page cache, so nothing reloads the whole page; fresh data only follows a change).
const scrolled = new Map<string, number>();
const here = () => location.pathname + location.search + location.hash;
const keepScroll = () => { scrolled.set(here(), scrollY); if (scrolled.size > 200) scrolled.delete(scrolled.keys().next().value!); };
function restoreScroll(at: string) { const y = scrolled.get(at) ?? 0; requestAnimationFrame(() => { scrollTo(0, y); if (y) setTimeout(() => { if (here() === at && Math.abs(scrollY - y) > 4) scrollTo(0, y); }, 150); }); }
export function goBack(fallback = '/') {
 if (navHistory.length > 1) {
  keepScroll();
  navHistory.pop();
  const prev = navHistory[navHistory.length - 1];
  history.replaceState(null, '', prev);
  sync();
  restoreScroll(prev);
  return;
 }
 go(fallback);
}
// Scrolls to the element the hash names, after the page under it has drawn (a frame, then one more for slow pages).
function toHash(hash: string, smooth: boolean) {
 const find = () => hash.length > 1 ? document.getElementById(decodeURIComponent(hash.slice(1))) : null;
 const scroll = (el: HTMLElement) => el.scrollIntoView({ behavior: smooth && !matchMedia('(prefers-reduced-motion: reduce)').matches ? 'smooth' : 'auto', block: 'start' });
 requestAnimationFrame(() => { const el = find(); if (el) scroll(el); else setTimeout(() => { const later = find(); if (later) scroll(later); }, 120); });
}
export function go(to: string, replace = false) {
 const url = new URL(to, location.href);
 // In AnnexOne Desktop, /desktop opens the app's own Settings window (desktop.ts); this page stays as it is.
 if (desktop && /^\/desktop(\/|$)/.test(url.pathname)) { desktop.settings(url.pathname.slice(9)); return; }
 const samePage = url.pathname === location.pathname && url.search === location.search;
 if (url.pathname + url.search + url.hash !== location.pathname + location.search + location.hash) {
  const next = url.pathname + url.search + url.hash;
  keepScroll();
  history[replace ? 'replaceState' : 'pushState'](null, '', next);
  if (replace) navHistory[navHistory.length - 1] = next;
  else navHistory.push(next);
 }
 sync();
 if (url.hash) toHash(url.hash, samePage);
 else if (!replace) scrollTo(0, 0);
}
addEventListener('popstate', () => {
 const cur = location.pathname + location.search + location.hash;
 // The page being left keeps its scroll too (the browser's own Back or Forward).
 const left = navHistory[navHistory.length - 1];
 if (left && left !== cur) scrolled.set(left, scrollY);
 if (navHistory.length > 1 && navHistory[navHistory.length - 2] === cur) navHistory.pop();
 else if (navHistory[navHistory.length - 1] !== cur) navHistory.push(cur);
 sync();
 if (location.hash) toHash(location.hash, false);
 else restoreScroll(cur);
});
// The browser's own scroll restoring would jump before the page has drawn; the app puts it back itself.
if ('scrollRestoration' in history) history.scrollRestoration = 'manual';
// Customers' pages are another app (main.ts): a link from one app to the other loads it whole; a link inside the app it is in
// stays in it. A shop's own web address is the public app alone.
const publicPath = /^\/(help|share)(\/|$)/;
const startedPublic = !!shopSlug || publicPath.test(location.pathname);
const otherApp = { test: (path: string) => !shopSlug && publicPath.test(path) !== startedPublic };
// Same-origin links change the page without reloading; new tabs, downloads, /api links and customers' pages behave normally.
document.addEventListener('click', e => {
 const a = (e.target as Element).closest?.('a');
 if (!a || e.defaultPrevented || e.button || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || a.target || a.hasAttribute('download')) return;
 const url = new URL(a.href, location.href);
 if (url.origin !== location.origin || url.pathname.startsWith('/api/') || otherApp.test(url.pathname)) return;
 e.preventDefault();
 go(url.pathname + url.search + url.hash);
});
// Links saved before path routing used the hash: #invoices/new. Only those (a module or page after the #) move; /#features is a
// place on the home page.
const oldHash = /^#(customers|products|racks|invoices|retail|estimates|payments|orders|expenses|commodities|metal-stock|employees|works|wages|settings|team|activity|backups|statistics|scanner|aes|storage|care|processes|reminders|ai|apps|marginer)(\/|$)/;
if (location.pathname === '/' && oldHash.test(location.hash)) go('/' + location.hash.slice(1).replace(/^commodities/, 'metal-stock').replace(/^statistics(?=$|\/)/, 'ai?tab=statistics'), true);
else if (location.hash) toHash(location.hash, false);
