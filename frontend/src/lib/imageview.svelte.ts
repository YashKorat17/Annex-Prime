// The full-size photo viewer (ImageViewer.svelte, opened once in App.svelte). A product's thumbnail anywhere (the products
// list, its card on a phone, its page, its form, the scanner) opens its photos here, at the one clicked; arrows and swipes go
// through the others.
// images are as stored on the record: image IDs, or data: URLs not yet saved.
import { shotOf, type Shot } from './flight';
// The thumbnail that was pressed, and where it stood: its photo grows out of it, and goes back into it when it is closed.
export interface Origin { img: HTMLImageElement; at: number; shot: Shot }
let pressed: { img: HTMLImageElement; when: number } | null = null;
document.addEventListener('click', e => { const img = (e.target as Element | null)?.closest?.('button, a')?.querySelector('img'); pressed = img ? { img, when: performance.now() } : null; }, true);
// The pressed thumbnail, when the press was just now and its photo is on the screen.
function originNow(at: number): Origin | null { const p = pressed; pressed = null; const shot = p && performance.now() - p.when < 1000 ? shotOf(p.img) : undefined; return p && shot ? { img: p.img, at, shot } : null; }
interface View { title: string; images: string[]; at: number }
let view = $state<View | null>(null);
let origin: Origin | null = null;
export const imageView = {
  get current() { return view; },
  get origin() { return origin; },
  close() { view = null; },
  step(by: number) { if (view && view.images.length > 1) view.at = (view.at + by + view.images.length) % view.images.length; },
  go(at: number) { if (view && at >= 0 && at < view.images.length) view.at = at; },
};

/** Opens the viewer on a record's stored images (IDs or data: URLs), at the one clicked. */
export function viewImages(images: string[], at = 0, title = '') {
  const list = images.filter(Boolean);
  if (!list.length) return;
  const start = Math.min(Math.max(0, at), list.length - 1);
  origin = originNow(start);
  view = { title, images: list, at: start };
}
