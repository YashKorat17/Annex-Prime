<script lang="ts">
 import { untrack } from 'svelte';
 import { Eye, RotateCcw, Save, LoaderCircle } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { fitOf, logoBox, logoRegion, logoShapes, logoShown, logoSizes, savedFit, type Fit, type LogoFit } from '$lib/logofit';
 // The logo's size and the part of it that prints (Settings → Business → Logo). The page beside it is the top of an A4 bill
 // drawn to scale, with the logo in its box as the PDF draws it (logofit.ts), and the whole image below it with the part that
 // prints left bright. Drag the logo in its box, or use the arrow keys, to choose the part; nothing saves until Save.
 let { src, saved, name, details, canEdit, save, preview, busy = false, previewing = false }: {
  src: string; saved?: LogoFit; name: string; details: string; canEdit: boolean;
  save: (fit: LogoFit | undefined) => Promise<unknown>; preview: (fit: LogoFit | undefined) => void; busy?: boolean; previewing?: boolean;
 } = $props();

 let fit = $state<Fit>(fitOf(undefined));
 // The saved framing comes in again after a save or another device's change; the one being set stays until then.
 let base = $derived(JSON.stringify(savedFit(fitOf(saved)) ?? null));
 $effect(() => { void base; untrack(() => { fit = fitOf(saved); }); });
 let changed = $derived(JSON.stringify(savedFit(fit) ?? null) !== base);

 let natural = $state({ w: 0, h: 0 });
 let pageWidth = $state(0);
 // The page is 210 mm wide; k is pixels a millimetre at the width it is drawn.
 let k = $derived(pageWidth ? pageWidth / 210 : 2.4);
 let region = $derived(natural.w ? logoRegion(fit, natural.w, natural.h) : null);
 let box = $derived(region ? logoBox(fit, region.w / region.h) : [fit.size, fit.size]);
 let scale = $derived(region ? (box[0] * k) / region.w : 1);
 let shown = $derived(natural.w ? logoShown(fit, natural.w, natural.h) : 1);
 // Which way the image can move in its box: only along a side where the box and the image differ.
 let roomX = $derived(region ? Math.abs(natural.w - region.w) > 0.5 : false);
 let roomY = $derived(region ? Math.abs(natural.h - region.h) > 0.5 : false);
 const clamp = (v: number) => Math.min(1, Math.max(0, v));

 // Dragging moves the image with the pointer: a pixel on screen is 1 / scale pixels of the image.
 let drag: { x: number; y: number; fx: number; fy: number } | null = null;
 function down(e: PointerEvent) { if (!canEdit || !region) return; (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId); drag = { x: e.clientX, y: e.clientY, fx: fit.x, fy: fit.y }; }
 function move(e: PointerEvent) {
  if (!drag || !region) return;
  const dx = (e.clientX - drag.x) / scale, dy = (e.clientY - drag.y) / scale;
  const spanX = natural.w - region.w, spanY = natural.h - region.h;
  if (roomX) fit.x = clamp(drag.fx - dx / spanX);
  if (roomY) fit.y = clamp(drag.fy - dy / spanY);
 }
 const up = () => { drag = null; };
 function key(e: KeyboardEvent) {
  if (!canEdit) return;
  const step = e.shiftKey ? 0.1 : 0.02;
  const to = ({ ArrowLeft: ['x', -step], ArrowRight: ['x', step], ArrowUp: ['y', -step], ArrowDown: ['y', step] } as Record<string, ['x' | 'y', number]>)[e.key];
  if (!to) return;
  e.preventDefault();
  // An arrow moves the image the way it points, so the part shown moves the other way.
  const [axis, d] = to, span = region ? (axis === 'x' ? natural.w - region.w : natural.h - region.h) : 0;
  if (span) fit[axis] = clamp(fit[axis] + (span > 0 ? -d : d));
 }
 const mm = (n: number) => `${(n * k).toFixed(2)}px`;
 // The page as pdf.ts lays out A4: a 15.75 mm margin, the header 11.8 mm down; the name and two lines of details beside
 // the logo, which is centred on them when it is shorter.
 const pad = 11.8, side = 15.75, textHeight = 15 * 0.3528 * 1.15 + 1.5 + 2 * 7.8 * 0.3528 * 1.35;
 let logoTop = $derived(Math.max(0, (Math.max(textHeight, box[1]) - box[1]) / 2));
 let rule = $derived(pad + Math.max(textHeight, 20, box[1]) + 2.5);
 const pt = (n: number) => `${(n * 0.3528 * k).toFixed(2)}px`;
 // The whole image below the page, at most 15rem across and 8rem high.
 let thumb = $derived(natural.w ? Math.min(240 / natural.w, 128 / natural.h) : 1);
</script>

<div class="grid gap-4">
 <!-- The top of an A4 bill, to scale: the logo in its box, the name and details beside it. -->
 <div class="overflow-hidden rounded-md border bg-neutral-100 p-2 sm:p-3">
  <div bind:clientWidth={pageWidth} class="relative bg-white shadow-sm" style:height={mm(rule + 6)} aria-label="The top of a bill as it prints">
   {#if region}
    <div class={['absolute overflow-hidden bg-white outline outline-1 outline-dashed outline-offset-1 outline-black/40 touch-none select-none',canEdit&&(roomX||roomY)?'cursor-grab active:cursor-grabbing':'']}
     style:left={mm(side)} style:top={mm(pad + logoTop)} style:width={mm(box[0])} style:height={mm(box[1])}
     role="slider" tabindex={canEdit ? 0 : -1} aria-label="Logo position: drag, or use the arrow keys" aria-valuenow={Math.round(fit.x * 100)} aria-valuemin={0} aria-valuemax={100}
     onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up} onkeydown={key}>
     <img {src} alt="" draggable="false" class="pointer-events-none absolute max-w-none" style:left={`${-region.x * scale}px`} style:top={`${-region.y * scale}px`} style:width={`${natural.w * scale}px`} style:height={`${natural.h * scale}px`}/>
    </div>
   {/if}
   <div class="absolute grid content-start gap-[0.3em] leading-tight" style:left={mm(side + box[0] + 4)} style:top={mm(pad)} style:right={mm(84)}>
    <span class="truncate font-bold text-neutral-900" style:font-size={pt(15)}>{name || 'Your business'}</span>
    <span class="line-clamp-3 text-neutral-500" style:font-size={pt(7.8)}>{details || 'Address, phone and GSTIN print here'}</span>
   </div>
   <div class="absolute grid justify-items-end gap-[0.3em] text-right" style:right={mm(side)} style:top={mm(pad)}>
    <span class="font-bold" style:font-size={pt(10.5)}>Tax invoice</span><span class="text-neutral-500" style:font-size={pt(8)}>INV-0001</span>
   </div>
   <div class="absolute bg-neutral-800" style:left={mm(side)} style:right={mm(side)} style:top={mm(rule)} style:height="1px"></div>
  </div>
 </div>
 <!-- Loads the image once to learn its size; the boxes draw from it. -->
 <img {src} alt="" class="hidden" onload={e=>{const i=e.currentTarget as HTMLImageElement;natural={w:i.naturalWidth,h:i.naturalHeight}}}/>

 <div class="grid gap-5 md:grid-cols-[auto_1fr] md:items-start">
  <figure class="grid justify-items-start gap-2 md:w-60">
   {#if region}<div class="relative overflow-hidden rounded border bg-white" style:width={`${natural.w * thumb}px`} style:height={`${natural.h * thumb}px`}>
    <img {src} alt="The whole logo" class="block size-full"/>
    <div class="pointer-events-none absolute rounded-[2px] outline outline-2 outline-black shadow-[0_0_0_999px_rgba(255,255,255,.72)]" style:left={`${region.x * thumb}px`} style:top={`${region.y * thumb}px`} style:width={`${region.w * thumb}px`} style:height={`${region.h * thumb}px`}></div>
   </div>{/if}
   <figcaption class={['text-sm',shown<0.999?'font-medium':'label']} aria-live="polite">{shown >= 0.999 ? 'The whole logo prints.' : `${Math.round(shown * 100)}% of the logo prints; the pale part is cut off.`}</figcaption>
  </figure>

  {#if canEdit}<div class="grid gap-4">
   <label class="grid gap-1.5"><span class="flex justify-between text-sm"><span>Height on the page</span><span class="label tabular-nums">{fit.size} mm{fit.size===logoSizes.base?' (usual)':''}</span></span><input type="range" min={logoSizes.min} max={logoSizes.max} step="1" bind:value={fit.size} class="accent-black"/></label>
   <fieldset class="grid gap-1.5"><legend class="mb-1.5 text-sm">Shape of the box</legend><ToggleGroup.Root type="single" variant="outline" size="sm" value={fit.shape} onValueChange={v=>{if(v)fit.shape=v as typeof fit.shape}} aria-label="Shape of the box">{#each logoShapes as [value, label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></fieldset>
   <label class="grid gap-1.5"><span class="flex justify-between text-sm"><span>Zoom</span><span class="label tabular-nums">{fit.zoom.toFixed(2)}×</span></span><input type="range" min="1" max="4" step="0.05" bind:value={fit.zoom} class="accent-black"/></label>
   {#if roomX}<label class="grid gap-1.5"><span class="text-sm">Left to right</span><input type="range" min="0" max="1" step="0.01" bind:value={fit.x} class="accent-black"/></label>{/if}
   {#if roomY}<label class="grid gap-1.5"><span class="text-sm">Top to bottom</span><input type="range" min="0" max="1" step="0.01" bind:value={fit.y} class="accent-black"/></label>{/if}
   <p class="label">Drag the logo in its box on the page above to choose the part that prints. The box keeps its place beside the business name, centred on it.</p>
   <div class="flex flex-wrap gap-2">
    <Button disabled={!changed||busy} onclick={()=>save(savedFit(fit))}>{#if busy}<LoaderCircle class="animate-spin" data-icon="inline-start"/>{:else}<Save data-icon="inline-start"/>{/if}Save size and position</Button>
    <Button variant="outline" disabled={previewing} onclick={()=>preview(savedFit(fit))}><Eye data-icon="inline-start"/>{previewing?'Making the preview…':'Preview on a sample invoice'}</Button>
    <Button variant="ghost" disabled={!savedFit(fit)} onclick={()=>fit=fitOf(undefined)}><RotateCcw data-icon="inline-start"/>As uploaded</Button>
   </div>
  </div>{/if}
 </div>
</div>
