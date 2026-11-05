<script lang="ts">
 import { Smartphone, Unlink } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import QrScanner from './QrScanner.svelte';
 import RackItems from './RackItems.svelte';
 import { findCode, readPair, sendScan, type Scan } from '$lib/scan';
 import { uid, type ERPRecord } from '$lib/types';
 // The phone side of scanning: scan the pairing code an invoice or rack page shows, then every product
 // scanned here appears on that page. A scanned rack lists its lines to pick, for a bill.
 let { records }: { records: ERPRecord[] } = $props();
 const key = 'annexprime-scan-pair';
 const saved = () => { try { return readPair(sessionStorage.getItem(key) || ''); } catch { return undefined; } };
 let pair = $state(saved()); let rack = $state<ERPRecord>(); let log = $state<{ text: string; ok: boolean }[]>([]);
 const note = (text: string, ok = true) => { log = [{ text, ok }, ...log].slice(0, 12); };
 function remember(code: string) { try { sessionStorage.setItem(key, code); } catch { /* no storage */ } }
 // While paired, this phone says hello so the computer can count it; a page that closed just stops answering.
 const device = uid();
 $effect(() => {
  const channel = pair?.channel; if (!channel) return;
  const hello = () => void sendScan(channel, { device }).catch(() => { /* the next hello tries again */ });
  hello(); const t = setInterval(hello, 20000);
  return () => { clearInterval(t); void sendScan(channel, { device, bye: true }).catch(() => { /* the page drops it by itself */ }); };
 });
 async function send(scan: Partial<Scan>, what: string) {
  if (!pair) return;
  try { await sendScan(pair.channel, { ...scan, device }); note(`Sent ${what}`); } catch (e) { note((e as Error).message, false); }
 }
 function scanned(code: string) {
  const p = readPair(code);
  if (p) { pair = p; rack = undefined; remember(code); note(`Paired with ${p.label}`); return; }
  if (!pair) { note('Scan the pairing code on the invoice or rack page first.', false); return; }
  const r = findCode(code, records);
  if (!r) note(`No product or rack has the code “${code}”.`, false);
  else if (r.kind === 'products') { rack = undefined; void send({ productId: r.id }, r.name); }
  else if (pair.target === 'rack') note(`${r.name} is a rack; scan products for it.`, false);
  // A box goes to the bill whole: a sale adds every line in it.
  else if (r.box) { rack = undefined; void send({ productId: '', rackId: r.id }, `Box ${r.name}`); }
  else rack = r;
 }
 function unpair() { pair = undefined; rack = undefined; try { sessionStorage.removeItem(key); } catch { /* no storage */ } }
</script>
<div class="mx-auto grid max-w-md gap-4">
 <div class="flex items-center justify-between gap-3 rounded-lg border p-4">
  <div class="flex min-w-0 items-center gap-3"><Smartphone class="size-5 shrink-0"/><div class="min-w-0"><div class="font-medium">{pair ? `Paired with ${pair.label}` : 'Not paired'}</div><div class="label">{pair ? 'Scan products' + (pair.target === 'doc' ? ' or racks' : '') + '; each one appears on that page.' : 'On the computer, press “Scan with phone” on an invoice or rack, then scan its code here.'}</div></div></div>
  {#if pair}<Button variant="outline" size="sm" onclick={unpair}><Unlink data-icon="inline-start"/>Unpair</Button>{/if}
 </div>
 <QrScanner continuous onscan={scanned}/>
 <!-- Without a camera (plain HTTP, or blocked), a code can be typed or sent by a barcode scanner. -->
 <Input aria-label="Type a code" placeholder="Or type a code and press Enter" onkeydown={e=>{const el=e.currentTarget;if(e.key==='Enter'&&el.value.trim()){scanned(el.value.trim());el.value=''}}}/>
 {#if rack}<RackItems {rack} {records} close={() => rack = undefined} onpick={(productId, touchBps) => { const name = records.find(x => x.id === productId)?.name || 'product'; void send({ productId, rackId: rack!.id, touchBps }, `${name} from ${rack!.name}`); }} onrack={() => { void send({ rackId: rack!.id }, `rack ${rack!.name} for the next lines`); rack = undefined; }}/>{/if}
 <ol class="grid gap-1">{#each log as l}<li class={['rounded-md px-3 py-2', l.ok ? 'bg-muted' : 'border border-destructive text-destructive']}>{l.text}</li>{/each}</ol>
</div>
