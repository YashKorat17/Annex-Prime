<script lang="ts">
 import { Eraser, Check, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 // A signature drawn with a finger, pen or mouse. "Use signature" hands back a PNG cut to the strokes (white
 // around them), which is uploaded like a scanned signature; a blank pad hands back nothing.
 let { save, cancel }: { save: (file: File) => Promise<void>; cancel: () => void } = $props();
 let canvas = $state<HTMLCanvasElement>();
 let drawing = false; let last: [number, number] | null = null;
 let box = $state<[number, number, number, number] | null>(null); // left, top, right, bottom of the strokes, in canvas pixels
 let busy = $state(false); let error = $state('');
 const pen = () => canvas!.getContext('2d')!;
 // The canvas holds device pixels, so lines stay sharp on phones; it is white, as JPEG and paper are.
 function setup(node: HTMLCanvasElement) {
  const ratio = Math.max(1, window.devicePixelRatio || 1), rect = node.getBoundingClientRect();
  node.width = Math.round(rect.width * ratio); node.height = Math.round(rect.height * ratio);
  const g = node.getContext('2d')!;
  g.fillStyle = '#fff'; g.fillRect(0, 0, node.width, node.height);
  g.lineCap = 'round'; g.lineJoin = 'round'; g.strokeStyle = '#111'; g.lineWidth = 2.6 * ratio;
 }
 function at(e: PointerEvent): [number, number] { const r = canvas!.getBoundingClientRect(); return [(e.clientX - r.left) * canvas!.width / r.width, (e.clientY - r.top) * canvas!.height / r.height]; }
 function grow([x, y]: [number, number]) { const w = pen().lineWidth; box = box ? [Math.min(box[0], x - w), Math.min(box[1], y - w), Math.max(box[2], x + w), Math.max(box[3], y + w)] : [x - w, y - w, x + w, y + w]; }
 function down(e: PointerEvent) { e.preventDefault(); canvas!.setPointerCapture(e.pointerId); drawing = true; last = at(e); const g = pen(); g.beginPath(); g.arc(last[0], last[1], g.lineWidth / 2, 0, Math.PI * 2); g.fillStyle = '#111'; g.fill(); grow(last); }
 function move(e: PointerEvent) { if (!drawing || !last) return; const p = at(e), g = pen(); g.beginPath(); g.moveTo(...last); g.lineTo(...p); g.stroke(); last = p; grow(p); }
 function up() { drawing = false; last = null; }
 function clear() { const g = pen(); g.fillStyle = '#fff'; g.fillRect(0, 0, canvas!.width, canvas!.height); box = null; error = ''; }
 async function use() {
  if (!box || !canvas) { error = 'Sign on the pad first.'; return; }
  const pad = 12, [l, t, r, b] = [Math.max(0, box[0] - pad), Math.max(0, box[1] - pad), Math.min(canvas.width, box[2] + pad), Math.min(canvas.height, box[3] + pad)];
  const out = Object.assign(document.createElement('canvas'), { width: Math.round(r - l), height: Math.round(b - t) });
  out.getContext('2d')!.drawImage(canvas, l, t, r - l, b - t, 0, 0, out.width, out.height);
  const blob = await new Promise<Blob | null>(done => out.toBlob(done, 'image/png'));
  if (!blob) { error = 'This browser could not save the drawing.'; return; }
  busy = true; error = '';
  try { await save(new File([blob], 'signature.png', { type: 'image/png' })); } catch (e) { error = (e as Error).message; } finally { busy = false; }
 }
</script>
<div class="grid gap-2">
 <canvas bind:this={canvas} {@attach setup} class="h-44 w-full max-w-lg touch-none rounded-md border border-dashed bg-white" aria-label="Signature pad: sign here" onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up} onpointerleave={up}></canvas>
 <div class="flex flex-wrap gap-2">
  <Button type="button" onclick={use} disabled={busy}><Check data-icon="inline-start"/>{busy ? 'Saving…' : 'Use signature'}</Button>
  <Button type="button" variant="outline" onclick={clear} disabled={busy}><Eraser data-icon="inline-start"/>Clear</Button>
  <Button type="button" variant="ghost" onclick={cancel} disabled={busy}><X data-icon="inline-start"/>Cancel</Button>
 </div>
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
</div>
