// A photo that opens out of its small copy and goes back into it, as in Apple's Photos: one copy of the picture travels over the
// page, between the place it was pressed and the place it stands large (the visitors' page of a link, the app's photo viewer).
// Only that one copy is seen on the way: the page hides the photo at both ends meanwhile, so no moment shows two. The copy is
// moved, scaled evenly and cut to its frame, so a square cut out of a tall photo opens into the whole photo without a jump. It
// is the page's own animation and not the browser's view transition, which fades one picture over the other, holds the whole
// page still while it runs and cannot be stopped half way.

/** Whether this person asked their device for less motion. */
export const calm = () => typeof matchMedia !== 'undefined' && matchMedia('(prefers-reduced-motion: reduce)').matches;
export const sheetCurve = 'cubic-bezier(0.32, 0.72, 0, 1)';

interface Box { left: number; top: number; width: number; height: number }
/** A photo as it stands on the page: all of it (full), the part of the page it is seen in (frame), and that part's corners. */
export interface Shot { src: string; w: number; h: number; full: Box; frame: Box; radius: number }

/** Where a photo stands now. frame is what cuts it (its tile); size is that of the same photo when this one is not here yet.
 * Nothing when the photo has not loaded or is not on the screen: it then opens without travelling. */
export function shotOf(img: HTMLImageElement | null | undefined, frame: Element | null | undefined = img, size?: { w: number; h: number }): Shot | undefined {
 if (!img || !frame) return;
 const w = size?.w || img.naturalWidth, h = size?.h || img.naturalHeight, r = frame.getBoundingClientRect();
 if (!w || !h || !r.width || !r.height || r.bottom < 0 || r.top > innerHeight || r.right < 0 || r.left > innerWidth) return;
 const covers = getComputedStyle(img).objectFit === 'cover', scale = (covers ? Math.max : Math.min)(r.width / w, r.height / h);
 const full = { width: w * scale, height: h * scale, left: r.left + (r.width - w * scale) / 2, top: r.top + (r.height - h * scale) / 2 };
 return { src: img.currentSrc || img.src, w, h, full, frame: covers ? r : full, radius: covers ? parseFloat(getComputedStyle(frame).borderTopLeftRadius) || 0 : 0 };
}

let landing: (() => void) | undefined;
/** Puts down a photo that is still on its way, at once: another one is about to leave. */
export const land = () => landing?.();

/** Takes the photo from one place to the other. It settles once it is there, was put down early (land) or the visitor scrolled. */
export function fly(from: Shot, to: Shot, duration = 460): Promise<void> {
 land();
 // The larger of the two places is the size the copy has, so it is never drawn larger than it is.
 const base = from.full.width > to.full.width ? from.full : to.full;
 const at = ({ full, frame, radius }: Shot): Keyframe => {
  const s = full.width / base.width, cut = (v: number) => `${Math.max(0, v / s)}px`;
  return { transform: `translate3d(${full.left - base.left}px, ${full.top - base.top}px, 0) scale(${s})`,
   clipPath: `inset(${cut(frame.top - full.top)} ${cut(full.left + full.width - frame.left - frame.width)} ${cut(full.top + full.height - frame.top - frame.height)} ${cut(frame.left - full.left)} round ${radius / s}px)` };
 };
 const copy = new Image();
 copy.decoding = 'sync'; copy.alt = ''; copy.src = from.src;
 copy.setAttribute('aria-hidden', 'true');
 copy.dataset.flight = '';
 Object.assign(copy.style, { position: 'fixed', zIndex: '60', left: `${base.left}px`, top: `${base.top}px`, width: `${base.width}px`, height: `${base.height}px`, maxWidth: 'none', transformOrigin: '0 0', pointerEvents: 'none', willChange: 'transform, clip-path' });
 document.body.append(copy);
 const move = copy.animate([at(from), at(to)], { duration, easing: sheetCurve, fill: 'both' });
 return new Promise(done => {
  const stop = () => { if (landing !== stop) return; landing = undefined; for (const type of ['wheel', 'touchmove'] as const) removeEventListener(type, stop); done(); requestAnimationFrame(() => { move.cancel(); copy.remove(); }); };
  landing = stop;
  for (const type of ['wheel', 'touchmove'] as const) addEventListener(type, stop, { passive: true });
  move.onfinish = stop;
 });
}

/** Reads something of a panel as it will stand once it has come in, while it is still on its way. */
export function settled<T>(panel: Element, read: () => T): T {
 const coming = panel.getAnimations().map(a => ({ a, at: a.currentTime }));
 for (const { a } of coming) a.currentTime = Number(a.effect?.getComputedTiming().endTime ?? 0);
 const value = read();
 for (const { a, at } of coming) a.currentTime = at;
 return value;
}
/** The next moment the page is drawn. A page in the background draws nothing, so it does not wait there for long. */
export const drawn = () => new Promise<void>(done => { const t = setTimeout(done, 100); requestAnimationFrame(() => { clearTimeout(t); done(); }); });

/** A photo fades in once it is here, instead of appearing line by line; one that is here already just stands there. */
export function soft(img: HTMLImageElement): void | (() => void) {
 if (calm() || img.complete) return;
 img.style.opacity = '0';
 const show = () => { img.style.opacity = ''; img.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 420, easing: 'ease-out' }); };
 // One that never comes is not kept invisible: whatever stands for it shows.
 const fail = () => { img.style.opacity = ''; };
 img.addEventListener('load', show, { once: true }); img.addEventListener('error', fail, { once: true });
 return () => { img.removeEventListener('load', show); img.removeEventListener('error', fail); };
}

/** A panel is pulled down with a finger and let go to close it; pulled only a little, it springs back. moves is what follows the
 * finger, dims what lightens behind it, and may says whether a pull can begin now (not while a list in it is scrolled). */
export const pull = (o: { moves: () => HTMLElement | null | undefined; dims: () => HTMLElement | null | undefined; may: (e: TouchEvent) => boolean; close: () => void }) => (node: HTMLElement) => {
 let x = 0, y = 0, at = 0, state: '' | 'maybe' | 'on' = '', last = { y: 0, t: 0 }, speed = 0;
 const start = (e: TouchEvent) => { state = e.touches.length === 1 && o.may(e) ? 'maybe' : ''; x = e.touches[0].clientX; y = e.touches[0].clientY; last = { y, t: e.timeStamp }; speed = 0; at = 0; };
 const move = (e: TouchEvent) => {
  if (!state) return;
  if (e.touches.length > 1) { back(); return; }
  const t = e.touches[0], dx = t.clientX - x, dy = t.clientY - y;
  if (state === 'maybe') { if (Math.abs(dx) < 7 && Math.abs(dy) < 7) return; if (dy <= 0 || Math.abs(dx) > dy) { state = ''; return; } state = 'on'; y = t.clientY; }
  if (e.cancelable) e.preventDefault();
  at = Math.max(0, t.clientY - y);
  speed = (t.clientY - last.y) / Math.max(1, e.timeStamp - last.t); last = { y: t.clientY, t: e.timeStamp };
  const panel = o.moves(), dim = o.dims();
  if (panel) panel.style.transform = `translate3d(0, ${at}px, 0)`;
  if (dim) dim.style.opacity = String(Math.max(0.25, 1 - at / innerHeight));
 };
 const back = () => {
  const on = state === 'on', panel = o.moves(), dim = o.dims(); state = '';
  if (!on || !panel) return;
  if (!calm()) { panel.animate([{ transform: panel.style.transform }, { transform: 'none' }], { duration: 380, easing: sheetCurve }); dim?.animate([{ opacity: dim.style.opacity }, { opacity: 1 }], { duration: 380 }); }
  panel.style.transform = ''; if (dim) dim.style.opacity = '';
 };
 const end = () => { if (state === 'on' && (at > 130 || at > 24 && speed > 0.55)) { state = ''; o.close(); } else back(); };
 node.addEventListener('touchstart', start, { passive: true }); node.addEventListener('touchmove', move, { passive: false });
 node.addEventListener('touchend', end); node.addEventListener('touchcancel', back);
 return () => { node.removeEventListener('touchstart', start); node.removeEventListener('touchmove', move); node.removeEventListener('touchend', end); node.removeEventListener('touchcancel', back); };
};
