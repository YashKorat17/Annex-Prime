// Signing out by itself: a company left open on a counter closes after 15 minutes without a touch, a key, the wheel or a
// scan. The server counts the same minutes for itself (auth.rs IDLE_LIMIT), so a closed tab or a sleeping computer ends
// too; while the person works, an open tab tells it so at most once a minute (POST /auth/keep). What the page asks by
// itself (live updates, prices) never counts as use.
const limit = 15 * 60_000, warnAt = 14 * 60_000, look = 10_000, every = 60_000;
// The last use is shared by the browser's tabs, as they share one sign-in: working in one keeps the others open.
const key = 'annex:used', toastId = 'idle';
let last = 0, sent = 0, timer = 0, warned = false;
// Loaded only when it has something to say, as the rest of the first page does.
const say = (show: boolean) => { warned = show; void import('svelte-sonner').then(({ toast }) => { if (show) toast.warning('Still there? You will be signed out in a minute.', { id: toastId, duration: Infinity, description: 'Touch the screen or press a key to stay signed in.' }); else toast.dismiss(toastId); }); };
let ping: () => Promise<unknown> = async () => {}, out: () => void = () => {};
function newest() { try { return Math.max(last, Number(localStorage.getItem(key)) || 0); } catch { return last; } }
// used marks the person as working here. A computer that wakes after the limit sends its first touch here before the
// timer runs: that touch ends the session and never starts it again.
export function used() {
 const now = Date.now();
 if (!timer || now - last < 2000) return;
 if (now - newest() >= limit) { leave(); return; }
 last = now;
 try { localStorage.setItem(key, String(now)); } catch { /* no storage: this tab counts alone */ }
 if (warned) say(false);
}
function leave() { const go = out; stopIdle(); go(); }
function check() {
 const now = Date.now(), idle = now - newest();
 if (idle >= limit) { leave(); return; }
 if (idle >= warnAt && !warned) say(true);
 else if (idle < warnAt && warned) say(false);
 // A ping that did not arrive goes again at the next look.
 if (last > sent && now - sent >= every) { sent = now; void ping().catch(() => { sent = 0; }); }
}
const signs = ['pointerdown', 'pointermove', 'keydown', 'wheel', 'touchstart'] as const;
// watchIdle starts counting once the person is signed in; called again while it runs, it changes nothing.
export function watchIdle(keep: () => Promise<unknown>, end: () => void) {
 ping = keep; out = end;
 if (timer) return;
 last = Date.now(); sent = 0; warned = false;
 try { localStorage.setItem(key, String(last)); } catch { /* no storage */ }
 for (const s of signs) addEventListener(s, used, { passive: true, capture: true });
 timer = window.setInterval(check, look);
}
export function stopIdle() {
 if (!timer) return;
 clearInterval(timer); timer = 0;
 for (const s of signs) removeEventListener(s, used, { capture: true });
 if (warned) say(false);
}
