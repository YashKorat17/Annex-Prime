<script lang="ts">
 import { Download, FileText } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import * as Dialog from '$lib/components/ui/dialog';
 import CadView from './CadView.svelte';
 import FileGlyph from './FileGlyph.svelte';
 import PictureTiles from './PictureTiles.svelte';
 import VideoPlayer from './VideoPlayer.svelte';
 import { isCad } from '$lib/cadimage';
 import { designCode, fileType, fileUrl, mainPicture, sizeText, stonesTotal, type StorageItem } from '$lib/storage';
 import { viewImages } from '$lib/imageview.svelte';
 import { bytes, dateLabel, grams, imageSrc } from '$lib/types';
 import { downloading } from '$lib/waiting.svelte';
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
 async function sheet() { try { await downloading(`design:${p.id}`, async () => (await import('$lib/designpdf')).exportDesignPDF(p, business), 'PDF'); } catch (e) { toast.error((e as Error).message); } }
</script>

<!-- A design has its shape on the left and what is known of it beside it, both in view at once; on a phone, and for a file without
     details, one stands under the other. -->
<Dialog.Root bind:open={() => true, v => { if (!v) onclose(); }}>
 <Dialog.Content class={['max-h-[94vh] gap-4 overflow-y-auto', s ? 'sm:max-w-3xl lg:max-w-6xl' : 'sm:max-w-4xl']}>
  <Dialog.Header class="pr-8">
   <Dialog.Title class="text-lg break-words" translate="no">{p.name}</Dialog.Title>
   <Dialog.Description>{[fileType(p) || p.mime || 'File', bytes(p.size), dateLabel(p.updatedAt), p.createdByName].filter(Boolean).join(' · ')}</Dialog.Description>
  </Dialog.Header>
  <div class={['grid items-start gap-4', s && 'lg:grid-cols-[minmax(0,1fr)_20rem] lg:gap-6']}>
   <div class="grid min-w-0 gap-3">
    {#if p.canDownload && !p.oneTime && isImage(p.mime)}
     <img src={fileUrl(p, { inline: true, quality: imageQuality === 'low' && p.hasThumb ? 'low' : undefined })} alt={p.name} class="max-h-[70vh] w-full rounded-md object-contain bg-muted/40"/>
     {#if p.hasThumb}
      <div class="flex items-center gap-1.5 text-xs">
       <span class="label">Quality:</span>
       <Button size="sm" variant={imageQuality === 'original' ? 'default' : 'outline'} onclick={() => imageQuality = 'original'}>Original</Button>
       <Button size="sm" variant={imageQuality === 'low' ? 'default' : 'outline'} onclick={() => imageQuality = 'low'}>Low (small)</Button>
      </div>
     {/if}
    {:else if p.canDownload && !p.oneTime && isVideo(p.mime)}
     <VideoPlayer item={p} onfresh={it => { p = it; onfresh(it); }}/>
    {:else if p.canDownload && !p.oneTime && isAudio(p.mime)}
     <audio src={fileUrl(p, { inline: true })} controls class="w-full"></audio>
    {:else if p.canDownload && !p.oneTime && isPdf(p.mime)}
     <iframe src={fileUrl(p, { inline: true })} title={p.name} class="h-[70vh] w-full rounded-md border"></iframe>
    {:else if p.canDownload && !p.oneTime && isCad(p.name)}
     <CadView item={p}/>
    {:else}
     <!-- The file itself does not show: its main picture does, where it has one. -->
     {#if s?.images?.length}<button type="button" class="bg-muted/40 block w-full cursor-zoom-in overflow-hidden rounded-md border" aria-label="Picture 1 full size" onclick={() => viewImages(s.images!, 0, p.name)}><img src={imageSrc(s.images[0])} alt="" decoding="async" class="max-h-[55vh] w-full object-contain"/></button>
     {:else}<span class="bg-muted text-muted-foreground grid h-40 place-items-center rounded-md"><FileGlyph item={p} class="size-12"/></span>{/if}
     {#if !p.canDownload}<p class="label text-center">You can see this file’s details; its download is not open to you.</p>
     {:else if p.oneTime}<p class="label text-center">You can download this file once.</p>
     {:else if !s?.images?.length}<p class="label text-center">This kind of file does not show here; download it to open it. A design saved as STL, OBJ, 3DM or STEP shows in 3D.</p>{/if}
    {/if}
    {#if s?.images?.length}<PictureTiles pictures={s.images.map(id => ({ key: id, src: imageSrc(id, true) }))} busy={choosing} onopen={i => viewImages(s.images!, i, p.name)} onmain={p.canChange ? i => void setMain(i) : undefined}/>{/if}
   </div>
   {#if s}<div class="grid min-w-0 gap-4">
    <dl class="divide-y border-y">{#each [['Category', s.category], ['Finished weight', s.weightMg ? grams(s.weightMg) : ''], ['Size', sizeText(s)], ['Code', designCode(p)]] as [label, value] (label)}{#if value}<div class="flex items-baseline justify-between gap-4 py-2"><dt class="text-muted-foreground shrink-0">{label}</dt><dd class={['min-w-0 text-right font-medium break-words tabular-nums', label === 'Code' && 'font-mono select-all']} translate="no">{value}</dd></div>{/if}{/each}</dl>
    {#if s.stones?.length}<section class="grid gap-1" aria-label="Diamonds and stones"><div class="flex flex-wrap items-baseline justify-between gap-x-3"><h3 class="font-medium">Diamonds and stones</h3><span class="label">{stonesTotal(s)}</span></div><table class="w-full text-left"><thead class="label"><tr><th class="py-1 pr-3 font-normal">Shape</th><th class="py-1 pr-3 font-normal">Size</th><th class="py-1 pr-3 text-right font-normal">Pieces</th><th class="py-1 text-right font-normal">Carat</th></tr></thead><tbody>{#each s.stones as t, i (i)}<tr class="border-t"><td class="py-1.5 pr-3">{t.shape || '—'}</td><td class="py-1.5 pr-3" translate="no">{t.size || '—'}</td><td class="py-1.5 pr-3 text-right tabular-nums">{t.pieces ?? 0}</td><td class="py-1.5 text-right tabular-nums">{t.caratMilli ? (t.caratMilli / 1000).toFixed(3) : '—'}</td></tr>{/each}</tbody></table></section>{/if}
    {#if s.notes}<p class="whitespace-pre-line">{s.notes}</p>{/if}
    {#if p.downloadedAt}<p class="label">Downloaded by {p.downloadedBy} · {dateLabel(p.downloadedAt)}</p>{/if}
    <div class="grid gap-2 sm:max-lg:grid-cols-2">{@render buttons('w-full')}</div>
   </div>{/if}
  </div>
  {#if !s && p.canDownload}<div class="flex justify-end">{@render buttons('')}</div>{/if}
 </Dialog.Content>
</Dialog.Root>

{#snippet buttons(style: string)}{#if p.canDownload}<Button class={style} onclick={() => { ontake(p); if (p.oneTime) onclose(); }}><Download data-icon="inline-start"/>{p.oneTime ? 'Download once' : 'Download'}</Button>{/if}{#if s}<Button variant="outline" class={style} title="A PDF sheet of its pictures and details" onclick={() => void sheet()}><FileText data-icon="inline-start"/>PDF of the design</Button>{/if}{/snippet}
