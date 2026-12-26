<script lang="ts">
 import { Download, FileText } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import * as Dialog from '$lib/components/ui/dialog';
 import CadView from './CadView.svelte';
 import PictureTiles from './PictureTiles.svelte';
 import VideoPlayer from './VideoPlayer.svelte';
 import { isCad } from '$lib/cadimage';
 import { designCode, fileUrl, mainPicture, sizeText, stonesTotal, type StorageItem } from '$lib/storage';
 import { viewImages } from '$lib/imageview.svelte';
 import { bytes, dateLabel, grams, imageSrc } from '$lib/types';
 // One file of Storage or of the CAD Designer opened: a photo, video, sound or PDF shows here, a CAD file in 3D (CadView.svelte), and a
 // design with its pictures, weight, size and stones. Who may change it chooses its main picture here. ontake downloads it; onfresh hands
 // on what the server says of it now.
 let {item,business,ontake,onfresh=()=>{},onclose}:{item:StorageItem;business:string;ontake:(item:StorageItem)=>void;onfresh?:(item:StorageItem)=>void;onclose:()=>void}=$props();
 // svelte-ignore state_referenced_locally
 let p = $state(item);
 let s = $derived(p.specs);
 let imageQuality = $state<'original'|'low'>('original');
 const isImage = (m?: string) => !!m?.startsWith('image/');
 const isVideo = (m?: string) => !!m?.startsWith('video/');
 const isAudio = (m?: string) => !!m?.startsWith('audio/');
 const isPdf = (m?: string) => m === 'application/pdf';
 let choosing = $state(false);
 async function setMain(i: number) {
  const id = s?.images?.[i];
  if (!id || choosing) return;
  choosing = true;
  try { p = await mainPicture(p, id); onfresh(p); toast.success('This is the main picture now'); } catch (e) { toast.error((e as Error).message); } finally { choosing = false; }
 }
 // A design's PDF sheet: its pictures and details, made in the browser (designpdf.ts).
 async function sheet() { try { const { exportDesignPDF } = await import('$lib/designpdf'); await exportDesignPDF(p, business); } catch (e) { toast.error((e as Error).message); } }
</script>

<Dialog.Root bind:open={() => true, v => { if (!v) onclose(); }}>
 <Dialog.Content class="max-h-[94vh] overflow-y-auto sm:max-w-4xl">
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
    <VideoPlayer item={p} onfresh={it => { p = it; onfresh(it); }}/>
   {:else if isAudio(p.mime)}
    <audio src={fileUrl(p, { inline: true })} controls class="w-full"></audio>
   {:else if isPdf(p.mime)}
    <iframe src={fileUrl(p, { inline: true })} title={p.name} class="h-[70vh] w-full rounded-md border"></iframe>
   {:else if isCad(p.name)}
    <CadView item={p}/>
   {:else if !s?.images?.length}
    <p class="label rounded-md border border-dashed px-4 py-8 text-center">This kind of file does not show here; download it to open it. A design saved as STL, OBJ, 3DM or STEP shows in 3D.</p>
   {/if}
   {#if s}
    <div class="grid gap-3 rounded-md border p-3 text-sm">
     {#if s.images?.length}<PictureTiles pictures={s.images.map(id => ({ key: id, src: imageSrc(id, true) }))} busy={choosing} onopen={i => viewImages(s.images!, i, p.name)} onmain={p.canChange ? i => void setMain(i) : undefined}/>{/if}
     <dl class="grid grid-cols-2 gap-x-4 gap-y-2 sm:grid-cols-4">{#each [['Code', designCode(p)], ['Category', s.category], ['Finished weight', s.weightMg ? grams(s.weightMg) : ''], ['Size', sizeText(s)]] as [label, value] (label)}{#if value}<div class="min-w-0"><dt class="label">{label}</dt><dd class="font-medium break-words" translate="no">{value}</dd></div>{/if}{/each}</dl>
     {#if s.stones?.length}<div><p class="font-medium">Diamonds and stones · {stonesTotal(s)}</p><table class="mt-1 w-full max-w-md text-left"><thead class="label"><tr><th class="py-1 pr-3 font-normal">Shape</th><th class="py-1 pr-3 font-normal">Size</th><th class="py-1 pr-3 text-right font-normal">Pieces</th><th class="py-1 text-right font-normal">Carat</th></tr></thead><tbody>{#each s.stones as t, i (i)}<tr class="border-t"><td class="py-1 pr-3">{t.shape || '—'}</td><td class="py-1 pr-3" translate="no">{t.size || '—'}</td><td class="py-1 pr-3 text-right tabular-nums">{t.pieces ?? 0}</td><td class="py-1 text-right tabular-nums">{t.caratMilli ? (t.caratMilli / 1000).toFixed(3) : '—'}</td></tr>{/each}</tbody></table></div>{/if}
     {#if s.notes}<p class="whitespace-pre-line">{s.notes}</p>{/if}
     {#if p.downloadedAt}<p class="label">Downloaded by {p.downloadedBy} · {dateLabel(p.downloadedAt)}</p>{/if}
    </div>
   {/if}
   {#if s || p.canDownload}<div class="flex flex-wrap justify-end gap-2">{#if s}<Button variant="outline" title="A PDF sheet of its pictures and details" onclick={() => void sheet()}><FileText data-icon="inline-start"/>PDF</Button>{/if}{#if p.canDownload}<Button variant="outline" onclick={() => { ontake(p); if (p.oneTime) onclose(); }}><Download data-icon="inline-start"/>{p.oneTime ? 'Download once' : 'Download'}</Button>{/if}</div>{/if}
  </div>
 </Dialog.Content>
</Dialog.Root>
