// use:fit — a tile's big figure (₹12,34,56,78,901.00 of sales, 1,20,00,000 records) stays on one line and shrinks to
// fit its tile, instead of spilling out of it or breaking in the middle of the number. It shrinks to 60% of its size
// at most; a figure longer still wraps (anywhere) at that size. It measures again when the tile's width or the figure
// changes, once a frame at most.
export function fit(node: HTMLElement) {
 let frame = 0, width = -1, text = '';
 const measure = () => {
  frame = 0;
  if (node.clientWidth === width && node.textContent === text) return;
  node.style.fontSize = ''; node.style.whiteSpace = 'nowrap'; node.style.overflowWrap = '';
  width = node.clientWidth; text = node.textContent ?? '';
  const need = node.scrollWidth;
  if (!width || need <= width) return;
  const base = parseFloat(getComputedStyle(node).fontSize), size = Math.floor(base * width / need * 10) / 10;
  if (size >= base * 0.6) { node.style.fontSize = `${size}px`; return; }
  node.style.fontSize = `${Math.round(base * 6) / 10}px`; node.style.whiteSpace = ''; node.style.overflowWrap = 'anywhere';
 };
 const queue = () => { if (!frame) frame = requestAnimationFrame(measure); };
 const sizes = new ResizeObserver(queue);
 sizes.observe(node);
 const changes = new MutationObserver(queue);
 changes.observe(node, { characterData: true, childList: true, subtree: true });
 queue();
 return { destroy() { if (frame) cancelAnimationFrame(frame); sizes.disconnect(); changes.disconnect(); } };
}
