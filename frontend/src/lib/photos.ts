// Photos anywhere in the workspace fade in the first time they arrive, instead of popping into their squares, and one that does
// not load leaves its grey square and not the browser's sign of a broken picture. It is done here once for every picture that
// waits its turn (loading="lazy"), so no page has to think of it. A picture already seen stands there at once, so lists that are
// drawn again do not blink.
import { calm } from './flight';
const seen = new Set<string>();
const lazy = (e: Event) => e.target instanceof HTMLImageElement && e.target.loading === 'lazy' ? e.target : null;
export function softPhotos() {
 const came = (e: Event) => {
  const img = lazy(e);
  if (!img) return;
  delete img.dataset.lost;
  const src = img.currentSrc || img.src;
  if (seen.has(src)) return;
  if (seen.size > 3000) seen.clear();
  seen.add(src);
  if (!calm()) img.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 320, easing: 'ease-out' });
 };
 const lost = (e: Event) => { const img = lazy(e); if (img && !img.alt) img.dataset.lost = ''; };
 // Neither event rises to the document, but both pass it on their way down.
 document.addEventListener('load', came, true); document.addEventListener('error', lost, true);
 return () => { document.removeEventListener('load', came, true); document.removeEventListener('error', lost, true); };
}
