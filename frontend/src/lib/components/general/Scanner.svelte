<script lang="ts">
 import { used } from '$lib/idle';
 import { Check, Package, Send, Smartphone, Unlink } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import QrScanner from './QrScanner.svelte';
 import RackItems from './RackItems.svelte';
 import { go } from '$lib/router.svelte';
 import { readDieCode } from '$lib/dies';
 import { readDesignCode } from '$lib/storage';
 import { findLabel, readPair, sendScan, type Scan } from '$lib/scan';
 import { beep } from '$lib/tone';
 import { imageSrc, piecesOf, qtyLabel, stockChip, stockTotal, uid, type ERPRecord } from '$lib/types';
 import { viewImages } from '$lib/imageview.svelte';
 // The phone side of scanning: scan the pairing code an invoice or rack page shows, then each product scanned here can be sent
 // to that page. Every scan beeps (high: found, low: not found) and what was found opens in a window: a product with its photo
 // and stock and a Send button, a rack with its lines to pick (for a bill), a box to send whole. Sending shows a short tick, so
 // it is plain the page got it, and the window closes by itself.
 // dies: whether the person's role opens the Dies page.
 let { records, dies = false }: { records: ERPRecord[]; dies?: boolean } = $props();
 // The link lives as long as this page: leaving it, or the page on the computer closing, ends it, and it is kept nowhere.
 let pair = $state<ReturnType<typeof readPair>>(); let log = $state<{ text: string; ok: boolean }[]>([]);
 const note = (text: string, ok = true) => { log = [{ text, ok }, ...log].slice(0, 12); };
 // What the window shows: the record scanned, and whether it is being sent or was just sent (the tick).
 let found = $state<ERPRecord>();
 // What a product's label says (touch, net weight, pieces), sent with it.
 let extra = $state<Partial<Scan>>({}); let open = $state(false); let sending = $state(false); let sent = $state('');
 // While paired, this phone says hello so the computer can count it. The page says when it closed (410); one that went without a
 // word (a crash, no network) answers nobody (404), and after three of those the phone lets go too.
 const device = uid();
 let missed = 0;
 function lost(e: unknown) {
  const status = (e as { status?: number }).status;
  if (status === 410 || (status === 404 && ++missed >= 3)) { const label = pair?.label; unpair(); note(`${label ?? 'The page'} closed, so the link ended. Scan its pairing code again.`, false); }
 }
 $effect(() => {
  const channel = pair?.channel; if (!channel) return;
  missed = 0;
  const hello = () => void sendScan(channel, { device }).then(() => { missed = 0; }, lost);
  hello(); const t = setInterval(hello, 20000);
  return () => { clearInterval(t); void sendScan(channel, { device, bye: true }).catch(() => { /* the page drops it by itself */ }); };
 });
 let closer: ReturnType<typeof setTimeout> | undefined;
 async function send(scan: Partial<Scan>, what: string) {
  if (!pair || sending) return;
  sending = true;
  try {
   await sendScan(pair.channel, { ...scan, device });
   note(`Sent ${what}`); sent = what;
   clearTimeout(closer); closer = setTimeout(() => { open = false; sent = ''; }, 750);
  } catch (e) { note((e as Error).message, false); beep(false); lost(e); } finally { sending = false; }
 }
 function show(r: ERPRecord) { clearTimeout(closer); sent = ''; found = r; open = true; }
 function scanned(code: string) {
  used(); // scanning is work, though nothing on the screen is touched
  if (sending || sent) return;
  // The QR code on a die opens the die, with its CAD files and products. A sticker printed before v1.98 holds the ID of its CAD design:
  // the Dies page finds the die by it too, or opens the design.
  const design = readDesignCode(code), die = readDieCode(code) || design;
  if (die && dies) { beep(); go(`/dies?die=${encodeURIComponent(die)}`); return; }
  if (design) { beep(); go(`/cad?design=${design}`); return; }
  const p = readPair(code);
  if (p) { beep(); pair = p; open = false; note(`Paired with ${p.label}`); return; }
  if (!pair) { beep(false); note('Scan the pairing code on the invoice or rack page first.', false); return; }
  const hit = findLabel(code, records), r = hit?.record;
  extra = hit ? { touchBps: hit.touchBps || (r?.kind === 'products' && r.stocks.length === 1 ? r.stocks[0].touchBps : 0), grossMg: hit.grossMg || undefined, bagMg: hit.bagMg || undefined, weightMg: hit.weightMg || undefined, pieces: hit.pieces || undefined, tag: hit.tag || undefined, rangeId: hit.rangeId || undefined } : {};
  if (!r) { beep(false); note(`No product or rack has the code “${code}”.`, false); return; }
  if (r.kind === 'racks' && pair.target === 'rack') { beep(false); note(`${r.name} is a rack; scan products for it.`, false); return; }
  beep(); show(r);
 }
 function unpair() { pair = undefined; open = false; }
 let photo = $derived(found?.kind === 'products' ? found.images[0] : '');
</script>
<svelte:window onpagehide={() => { if (pair) { void sendScan(pair.channel, { device, bye: true }).catch(() => {}); unpair(); } }}/>
<div class="mx-auto grid max-w-md gap-4">
 <div class="flex items-center justify-between gap-3 rounded-2xl border p-4">
  <div class="flex min-w-0 items-center gap-3"><Smartphone class="size-5 shrink-0"/><div class="min-w-0"><div class="font-medium">{pair ? `Paired with ${pair.label}` : 'Not paired'}</div><div class="label">{pair ? 'Scan products' + (pair.target === 'doc' ? ' or racks' : '') + '; each opens here to send to that page.' : 'On the computer, press “Scan with phone” on an invoice or rack, then scan its code here.'}</div></div></div>
  {#if pair}<Button variant="outline" size="sm" onclick={unpair}><Unlink data-icon="inline-start"/>Unpair</Button>{/if}
 </div>
 <QrScanner continuous onscan={scanned}/>
 <!-- Without a camera (plain HTTP, or blocked), a code can be typed or sent by a barcode scanner. -->
 <Input aria-label="Type a code" placeholder="Or type a code and press Enter" onkeydown={e=>{const el=e.currentTarget;if(e.key==='Enter'&&el.value.trim()){scanned(el.value.trim());el.value=''}}}/>
 <ol class="grid gap-1">{#each log as l}<li class={['rounded-md px-3 py-2', l.ok ? 'bg-muted' : 'border border-destructive text-destructive']}>{l.text}</li>{/each}</ol>
</div>

<Dialog.Root bind:open onOpenChange={o=>{if(!o){clearTimeout(closer);sent=''}}}>
 <Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-md">
  {#if sent}
   <div class="grid justify-items-center gap-3 py-8 text-center" role="status" aria-live="polite">
    <span class="sent-tick grid size-20 place-items-center rounded-full bg-green-600 text-white"><Check class="size-10" strokeWidth={3}/></span>
    <p class="sent-text text-lg font-semibold">Sent</p>
    <p class="label">{sent} is on {pair?.label}.</p>
   </div>
  {:else if found}
   <Dialog.Header><Dialog.Title>{found.kind === 'racks' ? `${found.box ? 'Box' : 'Rack'} ${found.name}` : found.name}</Dialog.Title><Dialog.Description>{[found.code, found.category, found.metal].filter(Boolean).join(' · ')}</Dialog.Description></Dialog.Header>
   {#if found.kind === 'products'}
    <div class="grid gap-3">
     {#if photo}<button type="button" class="block w-full cursor-zoom-in rounded-md" aria-label={`See the photos of ${found.name} full size`} onclick={()=>viewImages(found?.images??[],Math.max(0,found?.images.indexOf(photo)??0),found?.name)}><img loading="lazy" decoding="async" src={imageSrc(photo)} alt={found.name} class="max-h-56 w-full rounded-md border object-contain"/></button>{:else}<div class="grid h-28 place-items-center rounded-md border bg-muted text-muted-foreground"><Package class="size-8"/></div>{/if}
     <div class="flex items-center justify-between gap-2"><span class="label">In stock</span><span class="font-semibold tabular-nums">{qtyLabel(stockTotal(found), piecesOf(found.stocks))}</span></div>
     {#if found.stocks.length}<div class="grid gap-1.5"><span class="label">Select stock to send</span><div class="flex flex-wrap gap-1.5">{#each found.stocks as s}<button type="button" class={['rounded border px-2 py-1 text-xs tabular-nums transition-colors', extra.touchBps === s.touchBps ? 'border-primary bg-primary text-primary-foreground' : 'hover:bg-muted']} onclick={() => extra = { ...extra, touchBps: s.touchBps }}>{stockChip(s)}</button>{/each}</div></div>{/if}
     <Button size="lg" disabled={sending} onclick={()=>void send({ productId: found!.id, ...extra }, found!.name)}><Send data-icon="inline-start"/>{sending ? 'Sending…' : `Send to ${pair?.label ?? 'the page'}`}</Button>
    </div>
   {:else if found.box}
    <div class="grid gap-3">
     <p class="label">A box goes on the bill whole: a sale adds every line in it.</p>
     <div class="flex flex-wrap gap-1.5">{#each found.rackItems as i}<span class="rounded border px-1.5 py-0.5 text-xs tabular-nums">{i.productName} · {stockChip(i)}</span>{/each}</div>
     <Button size="lg" disabled={sending} onclick={()=>void send({ productId: '', rackId: found!.id }, `Box ${found!.name}`)}><Send data-icon="inline-start"/>{sending ? 'Sending…' : 'Send the box'}</Button>
    </div>
   {:else}
    {const rack = $derived(found)}
    <RackItems {rack} {records} close={() => open = false} onpick={(productId, touchBps) => { const name = records.find(x => x.id === productId)?.name || 'product'; void send({ productId, rackId: rack.id, touchBps }, `${name} from ${rack.name}`); }} onrack={() => void send({ rackId: rack.id }, `rack ${rack.name} for the next lines`)}/>
   {/if}
  {/if}
 </Dialog.Content>
</Dialog.Root>

<style>
 .sent-tick { animation: pop 0.35s cubic-bezier(0.2, 1.4, 0.4, 1) both; }
 .sent-text { animation: rise 0.3s 0.1s ease-out both; }
 @keyframes pop { from { transform: scale(0.3); opacity: 0; } to { transform: scale(1); opacity: 1; } }
 @keyframes rise { from { transform: translateY(6px); opacity: 0; } to { transform: none; opacity: 1; } }
 @media (prefers-reduced-motion: reduce) { .sent-tick, .sent-text { animation: none; } }
</style>
