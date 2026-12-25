<script lang="ts">
 import { onDestroy, onMount } from 'svelte';
 import { Download, FileText, QrCode } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import * as Dialog from '$lib/components/ui/dialog';
 import { api, type Reply } from '$lib/api';
 import { designCode, fileUrl, sizeText, stonesTotal, type StorageItem } from '$lib/storage';
 import { viewImages } from '$lib/imageview.svelte';
 import { bytes, dateLabel, grams, imageSrc } from '$lib/types';
 // One file of Storage or of the CAD Designer opened: a photo, video, sound or PDF shows here (a video in the quality the line carries), and a
 // design with its pictures, weight, size and stones. ontake downloads it; onfresh hands on what the server says of it now; onqr, in the CAD Designer, prints the design's QR code.
 let {item,business,ontake,onfresh=()=>{},onqr,onclose}:{item:StorageItem;business:string;ontake:(item:StorageItem)=>void;onfresh?:(item:StorageItem)=>void;onqr?:(item:StorageItem)=>void;onclose:()=>void}=$props();
 type VideoQuality = 'original'|'medium'|'low';
 // svelte-ignore state_referenced_locally
 let p = $state(item);
 let s = $derived(p.specs);
 let shut = false;
 let videoQuality = $state<VideoQuality>('original');
 let videoChunk = $state<number>(512 * 1024);
 let probingSpeed = $state(false);
 let measuredMbps = $state<number | null>(null);
 let imageQuality = $state<'original'|'low'>('original');
 onMount(() => void start(p));
 onDestroy(() => shut = true);
 const isImage = (m?: string) => !!m?.startsWith('image/');
 const isVideo = (m?: string) => !!m?.startsWith('video/');
 const isAudio = (m?: string) => !!m?.startsWith('audio/');
 const isPdf = (m?: string) => m === 'application/pdf';
 // A design's PDF sheet: its pictures and details, made in the browser (designpdf.ts).
 async function sheet() { try { const { exportDesignPDF } = await import('$lib/designpdf'); await exportDesignPDF(p, business); } catch (e) { toast.error((e as Error).message); } }

 function pickBySpeed(item: StorageItem, mbps: number): { quality: VideoQuality; chunk: number } {
  const q = item.qualities ?? ['original'];
  const conn = (navigator as unknown as { connection?: { saveData?: boolean } }).connection;
  let want: VideoQuality = 'original';
  let chunk = 2 * 1024 * 1024;
  if (conn?.saveData || mbps < 2) {
   want = 'low';
   chunk = 256 * 1024;
  } else if (mbps < 6 || (item.size > 150 * 1024 * 1024 && mbps < 10)) {
   want = 'medium';
   chunk = 768 * 1024;
  }
  if (want === 'low' && q.includes('low')) return { quality: 'low', chunk };
  if ((want === 'low' || want === 'medium') && q.includes('medium')) return { quality: 'medium', chunk };
  return { quality: 'original', chunk };
 }

 function detectConnectionQuality(item: StorageItem): VideoQuality {
  const q = item.qualities ?? ['original'];
  const conn = (navigator as unknown as { connection?: { effectiveType?: string; downlink?: number; saveData?: boolean } }).connection;
  let want: VideoQuality = 'original';
  if (conn?.saveData || conn?.effectiveType === 'slow-2g' || conn?.effectiveType === '2g' || (conn?.downlink !== undefined && conn.downlink < 1.5)) want = 'low';
  else if (conn?.effectiveType === '3g' || (conn?.downlink !== undefined && conn.downlink < 5)) want = 'medium';
  if (want === 'low' && q.includes('low')) return 'low';
  if ((want === 'low' || want === 'medium') && q.includes('medium')) return 'medium';
  return 'original';
 }

 async function start(item: StorageItem) {
  // What may not be downloaded does not open either; its details still show.
  if (!isVideo(item.mime) || !item.canDownload || item.oneTime) return;
  videoQuality = detectConnectionQuality(item);
  videoChunk = videoQuality === 'low' ? 256 * 1024 : videoQuality === 'medium' ? 768 * 1024 : 2 * 1024 * 1024;
  probingSpeed = true;
  let current = item;
  try {
   const res = await api<Reply<StorageItem>>(`/storage/${item.id}`);
   if (shut) return;
   current = res.data;
   p = current;
   onfresh(current);
  } catch { /* keep existing item */ }
  // Load an initial 256 KB chunk to measure real internet speed before streaming the rest.
  try {
   const q = current.qualities ?? ['original'];
   const probeQuality: VideoQuality = q.includes('low') ? 'low' : q.includes('medium') ? 'medium' : 'original';
   const t0 = performance.now();
   const r = await fetch(fileUrl(current, { inline: true, quality: probeQuality }), { headers: { Range: 'bytes=0-262143' }, credentials: 'same-origin', cache: 'no-store' });
   if (r.ok || r.status === 206) {
    const buf = await r.arrayBuffer();
    const sec = Math.max(0.01, (performance.now() - t0) / 1000);
    const mbps = (buf.byteLength * 8) / (sec * 1_000_000);
    if (!shut) {
     measuredMbps = Number(mbps.toFixed(1));
     const picked = pickBySpeed(current, mbps);
     videoQuality = picked.quality;
     videoChunk = picked.chunk;
    }
   }
  } catch { /* fall back to navigator.connection */ }
  if (!shut) probingSpeed = false;
  // If 720p/360p copies are still transcoding in the background, refresh qualities while open.
  if ((current.qualities?.length ?? 1) < 3) {
   const poll = async () => {
    for (let i = 0; i < 20; i++) {
     await new Promise(r => setTimeout(r, 3000));
     if (shut) return;
     try {
      const r = await api<Reply<StorageItem>>(`/storage/${current.id}`);
      if (shut) return;
      if ((r.data.qualities?.length ?? 1) > (p.qualities?.length ?? 1)) {
       p = r.data;
       onfresh(r.data);
       if ((r.data.qualities?.length ?? 1) >= 3) return;
      }
     } catch { return; }
    }
   };
   void poll();
  }
 }
</script>

<Dialog.Root bind:open={() => true, v => { if (!v) onclose(); }}>
 <Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl">
  <Dialog.Header>
   <Dialog.Title class="break-words" translate="no">{p.name}</Dialog.Title>
   <Dialog.Description>{bytes(p.size)} · {p.mime || 'File'}</Dialog.Description>
  </Dialog.Header>
  <div class="grid gap-3">
   {#if !p.canDownload}
    <p class="label rounded-md border border-dashed py-6 text-center">You can see this file’s details; its download is not open to you.</p>
   {:else if p.oneTime}
    <p class="label rounded-md border border-dashed py-6 text-center">You can download this file once.</p>
   {:else if isImage(p.mime)}
    <img src={fileUrl(p, { inline: true, quality: imageQuality === 'low' && p.hasThumb ? 'low' : undefined })} alt={p.name} class="max-h-[70vh] w-full rounded-md object-contain bg-muted/40"/>
    {#if p.hasThumb}
     <div class="flex items-center gap-1.5 text-xs">
      <span class="label">Quality:</span>
      <Button size="sm" variant={imageQuality === 'original' ? 'default' : 'outline'} onclick={() => imageQuality = 'original'}>Original</Button>
      <Button size="sm" variant={imageQuality === 'low' ? 'default' : 'outline'} onclick={() => imageQuality = 'low'}>Low (small)</Button>
     </div>
    {/if}
   {:else if isVideo(p.mime)}
    {#if probingSpeed}
     <div class="flex h-48 items-center justify-center rounded-md bg-black/90 text-sm text-white/80">Loading initial chunk &amp; checking internet speed…</div>
    {:else}
     {#key `${videoQuality}:${videoChunk}`}
      <video src={fileUrl(p, { inline: true, quality: videoQuality, chunk: videoChunk })} controls class="max-h-[70vh] w-full rounded-md bg-black"><track kind="captions"/></video>
     {/key}
    {/if}
    <div class="flex flex-wrap items-center gap-1.5 text-xs">
     <span class="label">Quality (auto by internet{measuredMbps !== null ? ` · ${measuredMbps} Mbps` : ''}):</span>
     {#each (p.qualities ?? ['original']) as q (q)}
      <Button size="sm" variant={videoQuality === q ? 'default' : 'outline'} class="capitalize" onclick={() => videoQuality = q as VideoQuality}>{q}</Button>
     {/each}
    </div>
   {:else if isAudio(p.mime)}
    <audio src={fileUrl(p, { inline: true })} controls class="w-full"></audio>
   {:else if isPdf(p.mime)}
    <iframe src={fileUrl(p, { inline: true })} title={p.name} class="h-[70vh] w-full rounded-md border"></iframe>
   {:else if !s}
    <p class="label py-8 text-center">Preview is not available for this file type.</p>
   {/if}
   {#if s}
    <div class="grid gap-3 rounded-md border p-3 text-sm">
     {#if s.images?.length}<div class="flex flex-wrap gap-2">{#each s.images as id, i (id)}<button type="button" class="size-20 overflow-hidden rounded-md border" aria-label={`Picture ${i + 1} full size`} onclick={() => viewImages(s.images!, i, p.name)}><img src={imageSrc(id, true)} alt="" loading="lazy" class="size-full object-cover"/></button>{/each}</div>{/if}
     <dl class="grid grid-cols-2 gap-x-4 gap-y-2 sm:grid-cols-4">{#each [['Code', designCode(p)], ['Category', s.category], ['Finished weight', s.weightMg ? grams(s.weightMg) : ''], ['Size', sizeText(s)]] as [label, value] (label)}{#if value}<div class="min-w-0"><dt class="label">{label}</dt><dd class="font-medium break-words" translate="no">{value}</dd></div>{/if}{/each}</dl>
     {#if s.stones?.length}<div><p class="font-medium">Diamonds and stones · {stonesTotal(s)}</p><table class="mt-1 w-full max-w-md text-left"><thead class="label"><tr><th class="py-1 pr-3 font-normal">Shape</th><th class="py-1 pr-3 font-normal">Size</th><th class="py-1 pr-3 text-right font-normal">Pieces</th><th class="py-1 text-right font-normal">Carat</th></tr></thead><tbody>{#each s.stones as t, i (i)}<tr class="border-t"><td class="py-1 pr-3">{t.shape || '—'}</td><td class="py-1 pr-3" translate="no">{t.size || '—'}</td><td class="py-1 pr-3 text-right tabular-nums">{t.pieces ?? 0}</td><td class="py-1 text-right tabular-nums">{t.caratMilli ? (t.caratMilli / 1000).toFixed(3) : '—'}</td></tr>{/each}</tbody></table></div>{/if}
     {#if s.notes}<p class="whitespace-pre-line">{s.notes}</p>{/if}
     {#if p.downloadedAt}<p class="label">Downloaded by {p.downloadedBy} · {dateLabel(p.downloadedAt)}</p>{/if}
    </div>
   {/if}
   {#if s || p.canDownload}<div class="flex flex-wrap justify-end gap-2">{#if onqr}<Button variant="outline" title="Its QR code, to stick on the die" onclick={() => onqr(p)}><QrCode data-icon="inline-start"/>QR code</Button>{/if}{#if s}<Button variant="outline" title="A PDF sheet of its pictures and details" onclick={() => void sheet()}><FileText data-icon="inline-start"/>PDF</Button>{/if}{#if p.canDownload}<Button variant="outline" onclick={() => { ontake(p); if (p.oneTime) onclose(); }}><Download data-icon="inline-start"/>{p.oneTime ? 'Download once' : 'Download'}</Button>{/if}</div>{/if}
  </div>
 </Dialog.Content>
</Dialog.Root>
