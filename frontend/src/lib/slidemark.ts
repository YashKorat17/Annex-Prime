// The mark of the chosen one slides to the one chosen next, as in Apple's segmented controls, instead of going out in one place and
// coming on in another. Put on a list of tabs, a row of choices or a menu of pages: it says where the chosen one stands (--mx, --my,
// --mw, --mh), and app.css draws the mark there. Their own mark is left out only while this one is on (data-mark).
const chosen = '[data-tabs-trigger][data-state="active"], [data-slot="toggle-group-item"][data-state="on"], [aria-current="page"]';
// Where a chosen one stands is read once the browser has laid the page out, and for all lists together before anything is written: read as
// each list was put up, every row of choices on a page made the browser lay out the whole half-built page again. A list's own size is
// told before its first paint, so the mark is there from the start.
const had = new WeakMap<HTMLElement, string>(), frames = new WeakMap<HTMLElement, number>();
function place(nodes: Iterable<HTMLElement>) {
 const found = [...nodes].map(node => ({ node, on: node.querySelector<HTMLElement>(chosen) }));
 // A list is what its mark is placed in only while it says so (app.css): said first, or where the chosen one stands is read from the page.
 for (const { node, on } of found) if (on) node.dataset.mark = '';
 const stand = found.map(({ on }) => on?.offsetWidth ? [on.offsetLeft, on.offsetTop, on.offsetWidth, on.offsetHeight] : undefined);
 found.forEach(({ node }, i) => {
  const at = stand[i];
  // Hidden with its page, or none chosen: the next look finds it.
  if (!at) { delete node.dataset.mark; delete node.dataset.markReady; had.delete(node); return; }
  const key = at.join(' '), before = had.get(node);
  if (key === before) return;
  had.set(node, key);
  ['--mx', '--my', '--mw', '--mh'].forEach((name, n) => node.style.setProperty(name, `${at[n]}px`));
  if (before !== undefined) return;
  // It slides from the second frame on, never into its first place.
  cancelAnimationFrame(frames.get(node) ?? 0);
  frames.set(node, requestAnimationFrame(() => frames.set(node, requestAnimationFrame(() => { node.dataset.markReady = ''; }))));
 });
}
// Another one chosen, or a name that changed: looked at once, in the frame that shows it.
const due = new Set<HTMLElement>(); let turn = 0;
function look(node: HTMLElement) { due.add(node); turn ||= requestAnimationFrame(() => { turn = 0; const nodes = [...due]; due.clear(); place(nodes); }); }
const sizes = typeof ResizeObserver === 'undefined' ? undefined : new ResizeObserver(seen => place(seen.map(x => x.target as HTMLElement)));
export function slideMark(node: HTMLElement) {
 if (!sizes) return;
 const state = new MutationObserver(() => look(node));
 sizes.observe(node); state.observe(node, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ['data-state', 'aria-current'] });
 return () => { sizes.unobserve(node); state.disconnect(); due.delete(node); cancelAnimationFrame(frames.get(node) ?? 0); had.delete(node); delete node.dataset.mark; delete node.dataset.markReady; };
}
