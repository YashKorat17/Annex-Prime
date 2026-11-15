<script lang="ts">
 // Settings → Printing & I/O Devices → Print structure: where the Print button sends invoices, payments and statements, and the
 // layout (print structure) each prints with on AnnexPrime Printing. A document with no structure chosen prints the very PDF the
 // app shows: the app sends that PDF to AnnexPrime Printing, which prints it as it is.
 import { untrack } from 'svelte';
 import { toast } from 'svelte-sonner';
 import { FileText, LayoutTemplate, Monitor, Save } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { getPrintingDevices, getPrintingLayouts } from '$lib/api';
 import { printRoutesOf, printDocTypes, type PrintDoc, type PrintRoutes, type PrintingDevice, type PrintingLayout } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';

 let { store, canEdit }: { store: WorkspaceStore; canEdit: boolean } = $props();
 const card = 'grid min-w-0 gap-4 rounded-lg border bg-white p-4 sm:p-5';
 const docs: [PrintDoc, string, string][] = [
  ['invoice', 'Invoices', 'Sales and purchase invoices, retail bills, estimates and orders.'],
  ['payment', 'Payments', 'Payment receipts, money or fine received or paid.'],
  ['statement', 'Statements', 'Customer and employee statements for a period.'],
 ];

 let routes = $state<PrintRoutes>(untrack(() => printRoutesOf(store.company)));
 let saved = $derived(JSON.stringify(printRoutesOf(store.company)));
 let dirty = $derived(JSON.stringify(routes) !== saved);
 let devices = $state<PrintingDevice[]>([]);
 let layouts = $state<PrintingLayout[]>([]);
 let loading = $state(true);
 let busy = $state(false);
 let error = $state('');

 async function load() {
  loading = true;
  try {
   const [d, l] = await Promise.all([getPrintingDevices(), getPrintingLayouts()]);
   devices = d.data ?? [];
   layouts = l.data ?? [];
  } catch (e) { error = (e as Error).message; } finally { loading = false; }
 }
 $effect(() => { void store.changes.printing; untrack(() => void load()); });

 const layoutsFor = (doc: PrintDoc) => layouts.filter(l => printDocTypes[doc].includes(l.type));
 const signedIn = $derived(devices.filter(d => d.connected));
 const defaultDevice = $derived(signedIn.find(d => d.isDefault) ?? signedIn[0]);
 const deviceFor = (doc: PrintDoc) => devices.find(d => d.id === routes[doc].deviceId) ?? defaultDevice;
 // A structure the company deleted, or a computer it removed, reads as the default until it is saved again.
 const missingLayout = (doc: PrintDoc) => !!routes[doc].layoutId && routes[doc].layoutId !== 'default' && !loading && !layouts.some(l => l.id === routes[doc].layoutId);

 function pickDevice(doc: PrintDoc, id: string) {
  routes[doc].deviceId = id;
  const dev = deviceFor(doc);
  if (routes[doc].printer && !dev?.printers?.some(p => p.name === routes[doc].printer)) routes[doc].printer = '';
 }
 async function save() {
  error = '';
  for (const [doc, name] of docs) if (missingLayout(doc)) { error = `The print structure chosen for ${name.toLowerCase()} is no longer there; choose another.`; return; }
  busy = true;
  try { toast.success((await store.updatePrintRoutes($state.snapshot(routes))).message); }
  catch (e) { error = (e as Error).message; } finally { busy = false; }
 }
</script>

<section class={card}>
 <div class="grid gap-0.5">
  <h3 class="font-semibold">Print structure</h3>
  <p class="label">Where Print sends each kind of document, and what it looks like there. A document with no structure chosen prints exactly the PDF the app shows; the app sends that PDF to AnnexPrime Printing, which prints it as it is. Structures are the layouts made in AnnexPrime Printing.</p>
 </div>
 <fieldset class="grid gap-4" disabled={!canEdit || busy}>
  <div class="grid gap-1.5"><span class="label">Print on</span>
   <div class="flex flex-wrap gap-2" role="radiogroup" aria-label="Print on">
    <label class="choice"><input type="radio" class="sr-only" value="app" bind:group={routes.via}/><Monitor class="size-4"/>AnnexPrime Printing</label>
    <label class="choice"><input type="radio" class="sr-only" value="" bind:group={routes.via}/><FileText class="size-4"/>This browser’s print dialog</label>
   </div>
   {#if routes.via === 'app' && !loading && !signedIn.length}<p class="text-destructive text-sm">No computer is signed in to AnnexPrime Printing yet; until one is, Print opens this browser’s print dialog.</p>{/if}
  </div>
  {#if routes.via === 'app'}
   <div class="grid gap-3">
    {#each docs as [doc, name, note] (doc)}
     {@const dev = deviceFor(doc)}
     <div class="grid gap-3 rounded-md border p-3 md:grid-cols-[minmax(0,12rem)_repeat(3,minmax(0,1fr))] md:items-end">
      <div class="grid gap-0.5"><span class="font-medium">{name}</span><span class="label">{note}</span></div>
      <label class="grid gap-1.5"><span class="label flex items-center gap-1"><LayoutTemplate class="size-3.5"/>Structure</span>
       <select class="select" bind:value={routes[doc].layoutId}>
        <option value="">Same PDF as the app</option>
        <option value="default">Default layout (starred in AnnexPrime Printing)</option>
        {#each layoutsFor(doc) as l (l.id)}<option value={l.id}>{l.name}{l.preset ? ' (built in)' : ''}</option>{/each}
        {#if missingLayout(doc)}<option value={routes[doc].layoutId}>Deleted structure</option>{/if}
       </select>
      </label>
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
   </div>
  {/if}
 </fieldset>
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
 {#if canEdit}<Button class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" onclick={save} disabled={busy || !dirty}><Save data-icon="inline-start"/>{busy ? 'Saving…' : 'Save print structure'}</Button>
 {:else}<p class="label">Only the owner and administrators can change this.</p>{/if}
</section>
