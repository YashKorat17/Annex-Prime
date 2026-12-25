// Motion for the public home page (Landing.svelte): one animation frame loop for the whole page that writes CSS custom
// properties, so every moving part is a transform in CSS and nothing lays the page out again while it scrolls.
//
//  scrolled()     --p: 0 while the element's top is at the bottom of the window, 1 when its bottom reaches the top (and
//                 --q, its progress while it is pinned: 0 when its top reaches the top of the window, 1 when its bottom does).
//  pointer        --mx, --my: where the pointer is over the element, -1 to 1 from its middle, eased.
//  seen()         data-seen once the element is a fifth in view (entrances); data-live while it is in view at all (loops
//                 run only then).
//  (scrolled)     --e: how far the element has scrolled out past the top of the window, 0 to 1 of its height.
// They are attachments: {@attach scrolled()}, {@attach pointer}, {@attach seen()}.
// With reduced motion none of them move anything: --p, --q are 1, --e, --mx, --my 0, and data-seen is set at once.

import { untrack } from 'svelte';

export const reducedMotion = () => typeof matchMedia !== 'undefined' && matchMedia('(prefers-reduced-motion: reduce)').matches;

type Job = () => void;
const jobs = new Set<Job>();
let frame = 0;
function loop() {
 frame = 0;
 for (const job of jobs) job();
 if (jobs.size) frame = requestAnimationFrame(loop);
}
function add(job: Job) {
 jobs.add(job);
 if (!frame) frame = requestAnimationFrame(loop);
 return () => { jobs.delete(job); if (!jobs.size && frame) { cancelAnimationFrame(frame); frame = 0; } };
}

const clamp = (v: number) => Math.min(1, Math.max(0, v));

// Scroll work runs once a frame while the page scrolls or resizes, and not at all while it stays still.
const onScroll = new Set<Job>();
let scrollFrame = 0;
const scrollTick = () => { if (!scrollFrame) scrollFrame = requestAnimationFrame(() => { scrollFrame = 0; for (const job of onScroll) job(); }); };
function addScroll(job: Job) {
 if (!onScroll.size) { addEventListener('scroll', scrollTick, { passive: true }); addEventListener('resize', scrollTick); }
 onScroll.add(job);
 job();
 return () => { onScroll.delete(job); if (!onScroll.size) { removeEventListener('scroll', scrollTick); removeEventListener('resize', scrollTick); } };
}

// progress, when given, hears p and q as they change; with reduced motion too, as it only follows the scrolling. It is
// called without being tracked: what it reads of the page's state must not attach all of this again when that changes.
export const scrolled = (progress?: (p: number, q: number) => void) => (node: HTMLElement) => {
 const still = reducedMotion();
 if (still) { node.style.setProperty('--p', '1'); node.style.setProperty('--q', '1'); node.style.setProperty('--e', '0'); if (!progress) return; }
 let last = '';
 // Nothing is written until it changes.
 const stop = addScroll(() => {
  const r = node.getBoundingClientRect(), vh = innerHeight;
  const p = clamp((vh - r.top) / (vh + r.height)), q = r.height > vh ? clamp(-r.top / (r.height - vh)) : clamp((vh - r.top) / vh);
  const e = clamp(-r.top / r.height);
  const key = `${p.toFixed(4)} ${q.toFixed(4)} ${e.toFixed(4)}`;
  if (key === last) return;
  last = key;
  if (!still) { node.style.setProperty('--p', p.toFixed(4)); node.style.setProperty('--q', q.toFixed(4)); node.style.setProperty('--e', e.toFixed(4)); }
  untrack(() => progress?.(p, q));
 });
 return stop;
};

export function pointer(node: HTMLElement) {
 if (reducedMotion() || matchMedia('(pointer: coarse)').matches) return;
 let tx = 0, ty = 0, x = 0, y = 0, stop: (() => void) | null = null;
 const run = () => {
  x += (tx - x) * 0.08; y += (ty - y) * 0.08;
  node.style.setProperty('--mx', x.toFixed(4)); node.style.setProperty('--my', y.toFixed(4));
  if (Math.abs(tx - x) < 0.001 && Math.abs(ty - y) < 0.001) { stop?.(); stop = null; }
 };
 const move = (e: PointerEvent) => {
  const r = node.getBoundingClientRect();
  tx = ((e.clientX - r.left) / r.width) * 2 - 1; ty = ((e.clientY - r.top) / r.height) * 2 - 1;
  stop ??= add(run);
 };
 const leave = () => { tx = 0; ty = 0; stop ??= add(run); };
 node.addEventListener('pointermove', move);
 node.addEventListener('pointerleave', leave);
 return () => { stop?.(); node.removeEventListener('pointermove', move); node.removeEventListener('pointerleave', leave); };
}

export const seen = (live?: (inView: boolean) => void) => (node: HTMLElement) => {
 if (reducedMotion() || typeof IntersectionObserver === 'undefined') { node.dataset.seen = ''; return; }
 const io = new IntersectionObserver(entries => {
  for (const e of entries) {
   if (e.intersectionRatio >= 0.2 || (e.isIntersecting && e.boundingClientRect.height > innerHeight)) node.dataset.seen = '';
   if (e.isIntersecting) node.dataset.live = ''; else delete node.dataset.live;
   live?.(e.isIntersecting);
  }
 }, { threshold: [0, 0.2] });
 io.observe(node);
 return () => io.disconnect();
};
