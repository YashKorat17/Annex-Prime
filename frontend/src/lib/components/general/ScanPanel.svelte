<script lang="ts">
 import QRCode from 'qrcode';
 import { Smartphone, Camera } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import RackItems from './RackItems.svelte';
 import { uid, type ERPRecord } from '$lib/types';
 import { pairCode, endScans, findLabel, listenScans, type Scan, type PairTarget } from '$lib/scan';
 import { beep } from '$lib/tone';
 import { used } from '$lib/idle';
 // Scanning for a bill or a rack: with this device's camera, or a paired phone (its Scanner page) that sends what it scans.
 // A bill also takes racks: pick a line of the scanned rack, or store the next lines on it.
 // read: finds what a code is where records may not hold it yet (a bill's form asks the server for it); without it records are all there is.
 let { target, label, records, read, metal, onscan, pairing = $bindable(false) }: { target: PairTarget; label: string; records: ERPRecord[]; read?: (code: string) => Promise<ReturnType<typeof findLabel>>; metal?: string; onscan: (s: Scan) => void; pairing?: boolean } = $props();
 // Each pairing has a link of its own, which ends with it: when the phone is stopped here, or this page goes.
 let channel = $state('');
 let connected = $state(false); let qr = $state(''); let camera = $state(false); let rack = $state<ERPRecord>(); let error = $state('');
 // Phones on this page's code: each says hello every 20 seconds, so one silent for 45 seconds has gone.
 let phones = $state<Record<string, { by: string; at: number }>>({});
 let devices = $derived(Object.values(phones));
 function heard(s: Scan) {
  if (s.device) { if (s.bye) delete phones[s.device]; else phones[s.device] = { by: s.by || 'Phone', at: Date.now() }; }
  if (s.productId || s.rackId) { used(); onscan(s); }
 }
 $effect(() => {
  if (!pairing) { connected = false; phones = {}; qr = ''; return; }
  const link = channel = uid();
  void QRCode.toDataURL(pairCode(link, target, label), { width: 220, margin: 1 }).then(url => { if (link === channel) qr = url; });
  const stop = listenScans(link, heard, c => connected = c);
  const sweep = setInterval(() => { for (const [id, p] of Object.entries(phones)) if (Date.now() - p.at > 45000) delete phones[id]; }, 5000);
  return () => { stop(); clearInterval(sweep); endScans(link); };
 });
 // Codes read one after another are taken in that order, however long finding each takes.
 let reading = Promise.resolve();
 function scanned(code: string) {
  used(); error = '';
  if (!read) { take(code, findLabel(code, records)); return; }
  reading = reading.then(async () => take(code, await read(code))).catch(e => { error = (e as Error).message; beep(false); });
 }
 function take(code: string, hit: ReturnType<typeof findLabel>) {
  const r = hit?.record;
  if (!r) { error = `No product or rack has the code “${code}”.`; beep(false); return; }
  beep(target === 'doc' || r.kind === 'products');
  if (r.kind === 'products') { rack = undefined; onscan({ productId: r.id, rackId: '', touchBps: hit!.touchBps, grossMg: hit!.grossMg || undefined, bagMg: hit!.bagMg || undefined, weightMg: hit!.weightMg || undefined, pieces: hit!.pieces || undefined, tag: hit!.tag || undefined, rangeId: hit!.rangeId || undefined }); }
  // A box goes onto the bill whole (the bill decides: a sale adds its lines); any other rack offers its lines.
  else if (target === 'doc' && r.box) { rack = undefined; onscan({ productId: '', rackId: r.id, touchBps: 0 }); }
  else if (target === 'doc') rack = r;
  else error = `${r.name} is a rack; scan a product.`;
 }
</script>
<!-- A tab that closes runs no clean-up of its own, so it ends the link here. -->
<svelte:window onpagehide={() => { if (pairing) { endScans(channel); pairing = false; } }}/>
<!-- contents: the buttons sit in the parent's row (a form card's title row) and what they open takes a full row of its own. -->
<div class="contents">
 <div class="flex flex-wrap gap-2">
  <Button type="button" variant="outline" size="sm" onclick={() => pairing = !pairing} title="F8"><Smartphone data-icon="inline-start"/>{pairing ? 'Stop phone' : 'Scan with phone'}</Button>
  <Button type="button" variant="outline" size="sm" onclick={() => camera = !camera}><Camera data-icon="inline-start"/>{camera ? 'Stop camera' : 'Scan with camera'}</Button>
 </div>
 {#if pairing}<div class="flex w-full flex-wrap items-center gap-3 rounded-md border p-3">
  {#if qr}<img src={qr} alt="Pairing QR code" class="size-36"/>{/if}
  <div class="grid max-w-xs gap-1"><strong>{connected ? `${devices.length} device${devices.length === 1 ? '' : 's'} connected` : 'Connecting…'}</strong>{#if devices.length}<span class="label">{[...new Set(devices.map(d => d.by))].join(', ')}</span>{/if}<span class="label">On the phone open <b>Scanner</b> in the sidebar and scan this code first. Then every product{target === 'doc' ? ' or rack' : ''} it scans appears here.</span></div>
 </div>{/if}
 {#if camera}<div class="w-full max-w-sm">{#await import('./QrScanner.svelte') then { default: QrScanner }}<QrScanner continuous onscan={scanned}/>{/await}</div>{/if}
 {#if error}<p class="text-destructive w-full" role="alert">{error}</p>{/if}
 {#if rack}<div class="w-full"><RackItems {rack} {records} {metal} close={() => rack = undefined} onpick={(productId, touchBps) => onscan({ productId, rackId: rack!.id, touchBps })} onrack={() => { onscan({ productId: '', rackId: rack!.id, touchBps: 0 }); rack = undefined; }}/></div>{/if}
</div>
