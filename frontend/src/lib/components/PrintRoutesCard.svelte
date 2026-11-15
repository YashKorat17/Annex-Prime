<script lang="ts">
 // Settings → Printing & I/O Devices → Instant Print: the computer running AnnexPrime Printing, and its printer, that Instant Print
 // sends each kind of document to. Print itself always opens this browser's print dialog. Documents go as the very PDF the app
 // builds; products print their 50 × 25 mm tag or barcode.
 import { untrack } from 'svelte';
 import { toast } from 'svelte-sonner';
 import { Save } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { getPrintingDevices } from '$lib/api';
 import { printRoutesOf, type PrintDoc, type PrintRoutes, type PrintingDevice } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';

 let { store, canEdit }: { store: WorkspaceStore; canEdit: boolean } = $props();
 const card = 'grid min-w-0 gap-4 rounded-lg border bg-white p-4 sm:p-5';
 const docs: [PrintDoc, string, string][] = [
  ['invoice', 'Invoices and other documents', 'Sales and purchase invoices, retail bills, estimates, orders, expenses, works and the rest.'],
  ['payment', 'Payments', 'Payment receipts, money or fine received or paid.'],
  ['statement', 'Statements', 'Customer and employee statements for a period.'],
  ['label', 'Labels', 'Product tags and barcodes (50 × 25 mm) and rack labels, usually on the label printer.'],
 ];

 let routes = $state<PrintRoutes>(untrack(() => printRoutesOf(store.company)));
 let saved = $derived(JSON.stringify(printRoutesOf(store.company)));
 let dirty = $derived(JSON.stringify(routes) !== saved);
 let devices = $state<PrintingDevice[]>([]);
 let loading = $state(true);
 let busy = $state(false);
 let error = $state('');

 async function load() {
  loading = true;
  try { devices = (await getPrintingDevices()).data ?? []; } catch (e) { error = (e as Error).message; } finally { loading = false; }
 }
 $effect(() => { void store.changes.printing; untrack(() => void load()); });

 const signedIn = $derived(devices.filter(d => d.connected));
 const defaultDevice = $derived(signedIn.find(d => d.isDefault) ?? signedIn[0]);
 const deviceFor = (doc: PrintDoc) => devices.find(d => d.id === routes[doc].deviceId) ?? defaultDevice;

 function pickDevice(doc: PrintDoc, id: string) {
  routes[doc].deviceId = id;
  const dev = deviceFor(doc);
  if (routes[doc].printer && !dev?.printers?.some(p => p.name === routes[doc].printer)) routes[doc].printer = '';
 }
 async function save() {
  error = ''; busy = true;
  try { toast.success((await store.updatePrintRoutes($state.snapshot(routes))).message); }
  catch (e) { error = (e as Error).message; } finally { busy = false; }
 }
</script>

<section class={card}>
 <div class="grid gap-0.5">
  <h3 class="font-semibold">Instant Print</h3>
  <p class="label">Print opens this browser’s print dialog. Instant Print sends the same PDF to AnnexPrime Printing, which prints it at once on the computer and printer chosen here; products print their tag or barcode.</p>
 </div>
 {#if !loading && !signedIn.length}<p class="text-destructive text-sm">No computer is signed in to AnnexPrime Printing yet; until one is, Instant Print cannot print.</p>{/if}
 <fieldset class="grid gap-3" disabled={!canEdit || busy}>
  {#each docs as [doc, name, note] (doc)}
   {@const dev = deviceFor(doc)}
   <div class="grid gap-3 rounded-md border p-3 md:grid-cols-[minmax(0,14rem)_repeat(2,minmax(0,1fr))] md:items-end">
    <div class="grid gap-0.5"><span class="font-medium">{name}</span><span class="label">{note}</span></div>
    <label class="grid gap-1.5"><span class="label">Computer</span>
     <select class="select" value={routes[doc].deviceId} onchange={e => pickDevice(doc, e.currentTarget.value)}>
      <option value="">Default{defaultDevice ? ` (${defaultDevice.name})` : ''}</option>
      {#each signedIn as d (d.id)}<option value={d.id}>{d.name}{d.online ? '' : ' · offline'}</option>{/each}
     </select>
    </label>
    <label class="grid gap-1.5"><span class="label">Printer</span>
     <select class="select" bind:value={routes[doc].printer} disabled={!dev}>
      <option value="">{dev?.defaultPrinter ? `Computer’s default (${dev.defaultPrinter})` : 'Computer’s default'}</option>
      {#each dev?.printers ?? [] as p (p.name)}<option value={p.name}>{p.name}</option>{/each}
     </select>
    </label>
   </div>
  {/each}
 </fieldset>
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
 {#if canEdit}<Button class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" onclick={save} disabled={busy || !dirty}><Save data-icon="inline-start"/>{busy ? 'Saving…' : 'Save Instant Print'}</Button>
 {:else}<p class="label">Only the owner and administrators can change this.</p>{/if}
</section>
