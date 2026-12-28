// The mark of the chosen tab slides to the one chosen next, as in Apple's segmented controls, instead of going out in one place and
// coming on in another. Put on a list of tabs: it says where the chosen one stands (--mx, --my, --mw, --mh), and app.css draws
// the mark there. The tabs' own mark is left out only while this one is on (data-mark).
export function slideMark(node: HTMLElement) {
 if (typeof ResizeObserver === 'undefined') return;
 let ready = 0, had = '';
 const put = () => {
  const on = node.querySelector<HTMLElement>('[data-slot="tabs-trigger"][data-state="active"]');
  // Hidden with its page, or none chosen: the next look finds it.
  if (!on?.offsetWidth) { delete node.dataset.mark; delete node.dataset.markReady; had = ''; return; }
  const at = [on.offsetLeft, on.offsetTop, on.offsetWidth, on.offsetHeight], key = at.join(' ');
  if (key === had) return;
  had = key;
  ['--mx', '--my', '--mw', '--mh'].forEach((name, i) => node.style.setProperty(name, `${at[i]}px`));
  if (node.dataset.mark === undefined) { node.dataset.mark = ''; cancelAnimationFrame(ready); ready = requestAnimationFrame(() => { ready = requestAnimationFrame(() => { node.dataset.markReady = ''; }); }); }
 };
 put();
 const size = new ResizeObserver(put), state = new MutationObserver(put);
 size.observe(node); state.observe(node, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ['data-state'] });
 return () => { cancelAnimationFrame(ready); size.disconnect(); state.disconnect(); };
}
