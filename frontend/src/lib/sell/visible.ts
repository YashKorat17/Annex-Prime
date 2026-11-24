// visible: runs fn when the element comes near the screen (margin ahead), so the shop fetches a row or the next page only when someone
// scrolls to it. With once (the default) it stops watching after the first time; otherwise it runs each time it comes back into view.
export function visible(node: Element, opts: { fn: () => void; once?: boolean; margin?: string }) {
 let { fn, once = true, margin = '400px' } = opts;
 const seen = new IntersectionObserver(entries => { if (entries.some(e => e.isIntersecting)) { fn(); if (once) seen.disconnect(); } }, { rootMargin: margin });
 seen.observe(node);
 return { update(next: typeof opts) { ({ fn, once = true, margin = '400px' } = next); }, destroy() { seen.disconnect(); } };
}
