// Path routing with the History API: /customers, /customers/new, /customers/<id>, /customers/<id>/edit. What each path shows
// is in routes.ts; this moves between them. hash: a place on the page (/#features), scrolled to once the page has drawn.
import { tick } from 'svelte';
import { desktop } from './desktop';
import { shopSlug } from './site';
/** back: the page on screen was come back to (Back or Forward), so it opens as it was left (pageMemory). swiped: the browser
 * itself slid that page in under the finger, so nothing on it should move again. key: the entry's name in the history, for a page
 * that stays on screen while its address moves (a folder opened in Storage). */
export const route = $state({ path: location.pathname, query: new URLSearchParams(location.search), hash: location.hash, back: false, swiped: false, key: '' });
const here = () => location.pathname + location.search + location.hash;
// Every entry the app makes in the browser's history says how many of the app's own stand before it (at), which address it
// was opened from (from), and has a name (key). The browser keeps that with the entry, through a reload too. So Back in the
// app is the browser's own Back: one press, one page. It used to write the page before over the one being left, which put
// the same page in the history twice and made a phone's Back look stuck.
interface Mark { at: number; key: string; from: string }
const newKey = () => Math.random().toString(36).slice(2, 12);
const markOf = (s: unknown) => { const m = s as Mark | null; return m && typeof m === 'object' && typeof m.at === 'number' && typeof m.key === 'string' ? { at: m.at, key: m.key, from: String(m.from ?? '') } : null; };
let mark: Mark = markOf(history.state) ?? { at: 0, key: newKey(), from: '' };
history.replaceState(mark, '');
const nav = $state({ at: mark.at });
route.key = mark.key;
let shown = here();
function sync(back: boolean, swiped = false) { nav.at = mark.at; shown = here(); route.key = mark.key; route.back = back; route.swiped = swiped; route.path = location.pathname; route.query = new URLSearchParams(location.search); route.hash = location.hash; }
export const canGoBack = () => nav.at > 0;

// ---------- a page as it was left ----------
// How far each entry was scrolled, and what its page kept of itself: both by the entry's name.
const scrolled = new Map<string, number>();
const kept = new Map<string, unknown>();
const put = <T>(map: Map<string, T>, key: string, v: T) => { map.delete(key); map.set(key, v); if (map.size > 200) map.delete(map.keys().next().value!); };
/** A page's memory of itself: its search, tabs, page number, whatever it hands to keep. was is what it kept when it was left,
 * there only when the page was come back to; a fresh visit starts afresh. Called while the page is being made. */
export function pageMemory<T extends object>(name: string): { was: Partial<T> | undefined; keep: (value: T) => void } {
 const key = `${mark.key}/${name}`;
 return { was: route.back ? kept.get(key) as Partial<T> | undefined : undefined, keep: value => put(kept, key, value) };
}
// The page is put back where it was left before it is painted when all it shows is in memory; when some of it is still on its
// way, as soon as the page is long enough. Whoever scrolls meanwhile is left alone.
let placing = 0;
for (const type of ['wheel', 'touchstart', 'keydown', 'pointerdown'] as const) addEventListener(type, () => { placing++; }, { passive: true, capture: true });
function restoreScroll(y: number) {
 const turn = ++placing;
 void tick().then(() => {
  const until = performance.now() + 1500;
  const place = () => { if (turn !== placing) return; scrollTo({ top: y, behavior: 'instant' }); if (Math.abs(scrollY - y) > 2 && performance.now() < until) requestAnimationFrame(place); };
  place();
 });
}

// ---------- moving ----------
export function goBack(fallback = '/') { if (mark.at > 0) history.back(); else go(fallback, true); }
// What the address asks of the page leave goes back to (?pay=1): put on it once it is there.
let onArrival = '';
/** Leaves a page there is nothing to come back to: a form that was saved. When the page it leads to is the one it was opened
 * from, this goes back to that one, as it was left; else that page takes its place. */
export function leave(to: string) {
 const path = to.split(/[?#]/)[0];
 if (mark.at > 0 && mark.from.split(/[?#]/)[0] === path) { onArrival = to === path ? '' : to; history.back(); } else go(to, true);
}
/** Leaves the page of a record that was deleted, for the page it was opened from, else its list. Another page of the same record
 * (its form, its labels) is no place to go back to. */
export function leaveGone(id: string, list: string) { if (mark.at > 0 && !mark.from.includes(id)) history.back(); else go(list, true); }
// Scrolls to the element the hash names, after the page under it has drawn (a frame, then one more for slow pages).
function toHash(hash: string, smooth: boolean) {
 const find = () => { try { return hash.length > 1 ? document.getElementById(decodeURIComponent(hash.slice(1))) : null; } catch { return null; } };
 const scroll = (el: HTMLElement) => el.scrollIntoView({ behavior: smooth && !matchMedia('(prefers-reduced-motion: reduce)').matches ? 'smooth' : 'auto', block: 'start' });
 requestAnimationFrame(() => { const el = find(); if (el) scroll(el); else setTimeout(() => { const later = find(); if (later) scroll(later); }, 120); });
}
export function go(to: string, replace = false) {
 const url = new URL(to, location.href);
 // In AnnexOne Desktop, /desktop opens the app's own Settings window (desktop.ts); this page stays as it is.
 if (desktop && /^\/desktop(\/|$)/.test(url.pathname)) { desktop.settings(url.pathname.slice(9)); return; }
 const samePage = url.pathname === location.pathname && url.search === location.search;
 const next = url.pathname + url.search + url.hash;
 if (next !== here()) {
  put(scrolled, mark.key, scrollY);
  // The same page with other tabs in its address keeps what it knows of itself.
  mark = replace ? { ...mark, key: url.pathname === location.pathname ? mark.key : newKey() } : { at: mark.at + 1, key: newKey(), from: shown };
  history[replace ? 'replaceState' : 'pushState'](mark, '', next);
 }
 placing++;
 sync(false);
 if (url.hash) toHash(url.hash, samePage);
 else if (!replace) scrollTo({ top: 0, behavior: 'instant' });
}
addEventListener('popstate', e => {
 // The page being left keeps its scroll too.
 put(scrolled, mark.key, scrollY);
 const to = markOf(e.state);
 // A place on the page typed into the address bar has no mark yet: it is a step forward.
 if (to) mark = to;
 else { mark = { at: mark.at + 1, key: newKey(), from: shown }; history.replaceState(mark, ''); }
 sync(!!to, !!(e as PopStateEvent & { hasUAVisualTransition?: boolean }).hasUAVisualTransition);
 const y = scrolled.get(mark.key), next = onArrival;
 onArrival = '';
 if (next) go(next, true);
 if (y === undefined && location.hash) toHash(location.hash, false);
 else restoreScroll(y ?? 0);
});
// The browser's own scroll restoring would jump before the page has drawn; the app puts it back itself.
if ('scrollRestoration' in history) history.scrollRestoration = 'manual';
// Customers' pages are another app (main.ts): a link from one app to the other loads it whole; a link inside the app it is in
// stays in it. A shop's own web address is the public app alone.
const publicPath = /^\/(help|share|catalog)(\/|$)/;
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
