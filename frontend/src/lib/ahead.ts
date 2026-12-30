// Pages made ready a moment before they are opened (v2.20). A press used to be when the work began: the page's code came first, then
// its records, each a trip to the server, and only then something was drawn. Now the code of the pages used most comes by itself while
// nobody is waiting (whenFree), and a link the pointer rests on, or a finger touches, has its page asked for already (watchLinks), so
// that it is mostly there when the press ends. Nothing here is needed for a page to open: what did not come ahead comes then, as before.

/** Someone who asked their browser to save data, or is on a very slow line, is sent only what they open. */
export const sparing = () => { const c = (navigator as Navigator & { connection?: { saveData?: boolean; effectiveType?: string } }).connection; return !!c?.saveData || /2g/.test(c?.effectiveType ?? ''); };

// Nothing is asked for ahead without a connection: code that failed to come once is not fetched again by the browser (App.svelte, shut).
const online = () => navigator.onLine ? Promise.resolve() : new Promise<void>(done => addEventListener('online', () => done(), { once: true }));

/** Runs each job in a free moment, one after another, never two at once. Returns what stops it. */
export function whenFree(jobs: (() => Promise<unknown>)[], after: number) {
 let stop = false, timer: ReturnType<typeof setTimeout> | undefined;
 const free = () => new Promise<void>(done => { if ('requestIdleCallback' in window) requestIdleCallback(() => done(), { timeout: 4000 }); else timer = setTimeout(done, 200); });
 timer = setTimeout(async () => { for (const job of jobs) { await free(); await online(); if (stop) return; await job().catch(() => { /* it comes when it is needed */ }); } }, after);
 return () => { stop = true; clearTimeout(timer); };
}

// A pointer on its way across a list rests on no row this long; a finger that scrolls has moved by then.
const rest = 65, touch = 45;
// At most this many pages a minute are asked for ahead, so that a pointer wandering over long lists stays far below what the server
// allows one person (600 requests a minute).
const most = 60;

/** Calls open with the address of a link of the app about to be pressed. Returns what stops it. */
export function watchLinks(open: (url: URL) => void) {
 let timer: ReturnType<typeof setTimeout> | undefined, on: Element | null = null, since = 0, count = 0;
 const later = (a: HTMLAnchorElement, wait: number) => {
  clearTimeout(timer);
  timer = setTimeout(() => {
   const url = new URL(a.href, location.href);
   if (url.origin !== location.origin || a.target || a.hasAttribute('download') || url.pathname.startsWith('/api/') || url.pathname === location.pathname) return;
   if (Date.now() - since > 60_000) { since = Date.now(); count = 0; }
   if (navigator.onLine && count++ < most && !sparing()) open(url);
  }, wait);
 };
 const link = (e: Event) => (e.target as Element | null)?.closest?.<HTMLAnchorElement>('a[href]') ?? null;
 const over = (e: PointerEvent) => { if (e.pointerType !== 'mouse') return; const a = link(e); if (a === on) return; on = a; if (a) later(a, rest); else clearTimeout(timer); };
 // A press on a link the pointer has rested on has been answered already; the store and the lists ask once for the same page.
 const down = (e: PointerEvent) => { const a = e.button ? null : link(e); if (a) later(a, e.pointerType === 'mouse' ? 0 : touch); };
 const cancel = () => clearTimeout(timer);
 document.addEventListener('pointerover', over, { passive: true });
 document.addEventListener('pointerdown', down, { passive: true });
 document.addEventListener('pointercancel', cancel, { passive: true });
 return () => { cancel(); document.removeEventListener('pointerover', over); document.removeEventListener('pointerdown', down); document.removeEventListener('pointercancel', cancel); };
}
