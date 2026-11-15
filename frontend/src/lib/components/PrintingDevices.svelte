<script lang="ts">
 // Settings → Printing: the computers signed in to AnnexPrime Printing (the desktop app beside the printers), who
 // signed each in, their printers, and the layouts the app prints with. Layouts are drawn and changed in the app;
 // this lists them. The list reloads on the company's live "printing" updates (a computer connecting, a job, a layout).
 import { untrack, onMount, onDestroy } from 'svelte';
 import { Laptop, Printer, RefreshCw, Star, Trash2, Zap, Copy, Radio, Sliders, CheckCircle2, FileText, Check, ArrowRight } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Badge } from '$lib/components/ui/badge';
 import { Input } from '$lib/components/ui/input';
 import * as Table from '$lib/components/ui/table';
 import { getPrintingDevices, setDefaultPrintingDevice, deletePrintingDevice, submitPrintJob, getPrintingLayouts, controlDevicePort, listenDeviceInput, sendDeviceInput } from '$lib/api';
 import type { PrintingDevice, PrintingLayout, DeviceInput, DevicePortConfig } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';

 let { store, canEdit }: { store: WorkspaceStore; canEdit: boolean } = $props();
 let devices = $state<PrintingDevice[]>([]);
 let layouts = $state<PrintingLayout[]>([]);
 let loading = $state(true);
 let busy = $state('');
 const server = location.host;
 const card = 'grid min-w-0 gap-4 rounded-lg border bg-white p-4 sm:p-5';

 // Real-time Device Port & Scale Input Stream
 let latestInput = $state<DeviceInput | null>(null);
 let streamConnected = $state(false);
 let stopStream: (() => void) | null = null;

 // User Experience Level Trimming Controls
 let selectedPort = $state('COM3');
 let baudRate = $state(9600);
 let trimMode = $state<'auto' | 'slice' | 'regex' | 'prefix_suffix'>('auto');
 let sliceStart = $state(0);
 let sliceEnd = $state(8);
 let regexPattern = $state('([0-9]+\\.?[0-9]*)');
 let rawTestString = $state('ST,GS,+0004.850 g\\r\\n');
 let testPreviewTrimmed = $derived((() => {
  const s = rawTestString.replace(/\\r|\\n/g, '');
  if (trimMode === 'slice') return s.slice(sliceStart, sliceEnd).trim();
  if (trimMode === 'regex') {
   try {
    const m = new RegExp(regexPattern).exec(s);
    return m ? (m[1] || m[0]) : s.trim();
   } catch { return s.trim(); }
  }
  const match = /[-+]?\s*([0-9]+\.?[0-9]*)/.exec(s);
  return match ? `${match[1]} g` : s.trim();
 })());

 // Layout Details Preview Modal
 let previewLayout = $state<PrintingLayout | null>(null);

 onMount(() => {
  stopStream = listenDeviceInput((data) => {
   latestInput = data;
  }, (c) => streamConnected = c);
 });

 onDestroy(() => {
  if (stopStream) stopStream();
 });

 async function triggerPort(d: PrintingDevice, action: 'open' | 'close') {
  busy = `port-${action}-${d.id}`;
  try {
   const res = await controlDevicePort(d.id, action, {
    port: selectedPort,
    baudRate,
    trimMode,
    sliceStart,
    sliceEnd,
    regex: regexPattern,
    unit: 'g'
   });
   toast.success(res.message || `Port ${action === 'open' ? 'opened' : 'closed'}`);
   await load();
  } catch (e) {
   toast.error((e as Error).message);
  } finally {
   busy = '';
  }
 }

 async function testSendSimulated() {
  busy = 'sim-test';
  try {
   await sendDeviceInput({
    port: selectedPort,
    rawValue: rawTestString,
    trimmedValue: testPreviewTrimmed,
    numericValue: parseFloat(testPreviewTrimmed) || 0,
    unit: 'g'
   });
   toast.success('Test input pushed to live SSE stream');
  } catch (e) {
   toast.error((e as Error).message);
  } finally {
   busy = '';
  }
 }

 async function load() {
  loading = true;
  try {
   const [d, l] = await Promise.all([getPrintingDevices(), getPrintingLayouts()]);
   devices = d.data ?? [];
   layouts = l.data ?? [];
  } catch (e) { toast.error((e as Error).message); } finally { loading = false; }
 }
 $effect(() => { void store.changes.printing; void store.changes.all; untrack(() => void load()); });

 async function run(key: string, work: () => Promise<{ message?: string }>) {
  busy = key;
  try { const r = await work(); if (r.message) toast.success(r.message); await load(); }
  catch (e) { toast.error((e as Error).message); } finally { busy = ''; }
 }
 const makeDefault = (d: PrintingDevice, printer?: string) => run('def-' + d.id + (printer ?? ''), () => setDefaultPrintingDevice(d.id, printer));
 const remove = (d: PrintingDevice) => { if (confirm(`Remove ${d.name}? AnnexPrime Printing there is signed out and has to sign in again.`)) void run('del-' + d.id, () => deletePrintingDevice(d.id)); };
 const test = (d: PrintingDevice) => run('test-' + d.id, () => submitPrintJob({ deviceId: d.id, type: 'receipt', title: 'Test print', autoPrint: true, data: { header: { title: 'AnnexPrime Printing', subtitle: 'Test print' }, meta: [{ label: 'Computer', value: d.name }, { label: 'Printer', value: d.defaultPrinter || 'Default' }], footer: ['If you can read this, printing from the web works.'] } }));
 const copyServer = async () => { try { await navigator.clipboard.writeText(server); toast.success('Server address copied'); } catch { toast.error('Copy it from the address bar'); } };

 const when = (at?: string) => !at || at.startsWith('0001') ? 'never' : new Intl.DateTimeFormat('en-IN', { day: 'numeric', month: 'short', hour: 'numeric', minute: '2-digit' }).format(new Date(at));
 const size = (l: PrintingLayout) => `${l.widthMm} × ${l.heightMm || 'roll'}${l.heightMm ? ' mm' : ''}`;
 const typeName: Record<string, string> = { product: 'Product tag', rack: 'Rack label', customer: 'Customer card', invoice: 'Invoice', retail: 'Retail bill', payment: 'Payment receipt', statement: 'Statement', work: 'Work slip', custom: 'Custom' };
 const status = (d: PrintingDevice) => !d.connected ? { label: 'Signed out', variant: 'outline' as const } : d.online ? { label: 'Online', variant: 'default' as const } : { label: 'Offline', variant: 'secondary' as const };
</script>

<section class={card}>
 <div class="flex flex-wrap items-start justify-between gap-3">
  <div class="grid gap-0.5">
   <h3 class="font-semibold">AnnexPrime Printing</h3>
   <p class="label">The desktop app beside your printers prints tags, bills and receipts sent from here at once, with no print dialog. Install it, enter this server's address and sign in once as the owner, an admin or a manager.</p>
  </div>
  <Button variant="outline" size="sm" onclick={load} disabled={loading}><RefreshCw data-icon="inline-start" class={loading ? 'animate-spin' : ''} />Refresh</Button>
 </div>
 <div class="flex flex-wrap items-center gap-2 rounded-md bg-muted px-3 py-2 text-sm">
  <span class="text-muted-foreground">Server address</span><code class="font-semibold">{server}</code>
  <Button variant="ghost" size="icon-sm" onclick={copyServer} aria-label="Copy the server address"><Copy /></Button>
 </div>

 {#if !loading && devices.length === 0}
  <div class="grid justify-items-center gap-1 rounded-md border border-dashed p-6 text-center">
   <Laptop class="size-6 text-muted-foreground" />
   <p class="font-medium">No computer is signed in yet</p>
   <p class="label max-w-md">Open AnnexPrime Printing on the computer with the printers and sign in; it shows here with who signed it in.</p>
  </div>
 {:else}
  <div class="grid gap-3">
   {#each devices as d (d.id)}
    {@const s = status(d)}
    <div class="grid gap-3 rounded-md border p-3 {d.isDefault ? 'border-foreground/40' : ''}">
     <div class="flex flex-wrap items-start justify-between gap-2">
      <div class="flex min-w-0 items-start gap-2.5">
       <Laptop class="mt-0.5 size-4 shrink-0 text-muted-foreground" />
       <div class="grid min-w-0 gap-0.5">
        <div class="flex flex-wrap items-center gap-1.5"><span class="truncate font-medium">{d.name}</span><Badge variant={s.variant}>{s.label}</Badge>{#if d.isDefault}<Badge variant="outline"><Star />Default</Badge>{/if}</div>
        <p class="label">{d.userName ? `Signed in by ${d.userName} · ${when(d.signedInAt)}` : 'Signed in by a removed account'} · last seen {when(d.lastSeen)}{d.ip ? ` · ${d.ip}` : ''}{d.version ? ` · v${d.version}` : ''}</p>
       </div>
      </div>
      <div class="flex flex-wrap gap-1.5">
       {#if canEdit && !d.isDefault && d.connected}<Button variant="outline" size="sm" disabled={!!busy} onclick={() => makeDefault(d)}><Star data-icon="inline-start" />Make default</Button>{/if}
       <Button variant="outline" size="sm" disabled={!!busy || !d.connected} onclick={() => test(d)}><Zap data-icon="inline-start" />{busy === 'test-' + d.id ? 'Sending…' : 'Test print'}</Button>
       {#if canEdit}<Button variant="ghost" size="icon-sm" disabled={!!busy} onclick={() => remove(d)} aria-label="Remove {d.name}"><Trash2 /></Button>{/if}
      </div>
     </div>
     {#if d.printers?.length}
      <div class="grid gap-1.5 sm:grid-cols-2">
       {#each d.printers as p (p.name)}
        {@const chosen = d.defaultPrinter ? d.defaultPrinter === p.name : p.isDefault}
        <div class="flex min-w-0 items-center justify-between gap-2 rounded-md border px-2.5 py-1.5 text-sm {chosen ? 'bg-muted' : ''}">
         <span class="flex min-w-0 items-center gap-2"><Printer class="size-3.5 shrink-0 text-muted-foreground" /><span class="truncate" title={p.name}>{p.name}</span><span class="label shrink-0 capitalize">{p.kind ?? ''}</span></span>
         {#if chosen}<Badge variant="secondary">Prints here</Badge>{:else if canEdit}<Button variant="ghost" size="xs" disabled={!!busy} onclick={() => makeDefault(d, p.name)}>Use this</Button>{/if}
        </div>
       {/each}
      </div>
     {:else if d.connected}<p class="label">No printers reported yet.</p>{/if}

     <!-- Hardware Device & COM Port Connection (Connects when we say Port Open) -->
     <div class="mt-2 rounded-md border border-dashed p-3">
      <div class="flex flex-wrap items-center justify-between gap-2 mb-2">
       <div class="flex items-center gap-2">
        <Radio class="size-4 text-foreground" />
        <span class="text-xs font-semibold">Hardware Port & Device Scale Input</span>
        {#if d.portConfig?.open}
         <span class="inline-flex items-center gap-1 rounded-full bg-emerald-50 px-2 py-0.5 text-[10px] font-medium text-emerald-700 border border-emerald-200">
          <span class="size-1.5 rounded-full bg-emerald-500 animate-pulse"></span>
          Port {d.portConfig.port || selectedPort} Open
         </span>
        {:else}
         <span class="inline-flex items-center gap-1 rounded-full bg-muted px-2 py-0.5 text-[10px] font-medium text-muted-foreground">
          Port Closed
         </span>
        {/if}
       </div>

       <div class="flex items-center gap-2">
        {#if d.portConfig?.open}
         <Button variant="outline" size="sm" class="h-7 text-xs text-destructive hover:bg-destructive/10" disabled={busy === `port-close-${d.id}`} onclick={() => triggerPort(d, 'close')}>
          Close Port
         </Button>
        {:else}
         <Button variant="default" size="sm" class="h-7 text-xs bg-black text-white hover:bg-black/90" disabled={busy === `port-open-${d.id}` || !d.connected} onclick={() => triggerPort(d, 'open')}>
          Open Port
         </Button>
        {/if}
       </div>
      </div>

      <!-- Controls -->
      <div class="grid gap-2.5 sm:grid-cols-4 text-xs">
       <label class="grid gap-1">
        <span class="label">Port</span>
        <Input class="h-7 text-xs font-mono" bind:value={selectedPort} placeholder="COM3" />
       </label>
       <label class="grid gap-1">
        <span class="label">Baud Rate</span>
        <select class="h-7 rounded-md border bg-background px-2 text-xs" bind:value={baudRate}>
         <option value={9600}>9600 bps</option>
         <option value={4800}>4800 bps</option>
         <option value={2400}>2400 bps</option>
         <option value={19200}>19200 bps</option>
         <option value={115200}>115200 bps</option>
        </select>
       </label>
       <label class="grid gap-1">
        <span class="label">Value Trimming</span>
        <select class="h-7 rounded-md border bg-background px-2 text-xs" bind:value={trimMode}>
         <option value="auto">Smart Weight (Auto)</option>
         <option value="slice">Slice [Start : End]</option>
         <option value="regex">Regex Match</option>
        </select>
       </label>
       {#if trimMode === 'slice'}
        <div class="grid grid-cols-2 gap-1.5">
         <label class="grid gap-1">
          <span class="label">Start</span>
          <Input type="number" class="h-7 text-xs" bind:value={sliceStart} min="0" />
         </label>
         <label class="grid gap-1">
          <span class="label">End</span>
          <Input type="number" class="h-7 text-xs" bind:value={sliceEnd} min="1" />
         </label>
        </div>
       {:else if trimMode === 'regex'}
        <label class="grid gap-1">
         <span class="label">Pattern</span>
         <Input class="h-7 text-xs font-mono" bind:value={regexPattern} />
        </label>
       {:else}
        <div class="flex items-end">
         <span class="text-[11px] text-muted-foreground pb-1">Extracts numeric scale weight</span>
        </div>
       {/if}
      </div>

      <!-- Real-time Live SSE Output Stream -->
      <div class="mt-2.5 flex flex-wrap items-center justify-between gap-2 rounded bg-muted/60 px-3 py-2 text-xs">
       <div class="flex items-center gap-2">
        <span class="size-2 rounded-full {streamConnected ? 'bg-emerald-500 animate-pulse' : 'bg-muted-foreground'}"></span>
        <span class="font-medium">Live SSE Stream:</span>
        {#if latestInput}
         <code class="font-mono bg-white px-1.5 py-0.5 rounded border text-black font-semibold">{latestInput.port}: {latestInput.trimmedValue} {latestInput.unit || 'g'}</code>
         <span class="label text-[10px]">(Raw: "{latestInput.rawValue?.trim()}")</span>
        {:else if d.lastInput}
         <code class="font-mono bg-white px-1.5 py-0.5 rounded border text-black font-semibold">{d.lastInput.port}: {d.lastInput.trimmedValue} {d.lastInput.unit || 'g'}</code>
        {:else}
         <span class="label italic">Waiting for device input... (Press "Open Port" to connect)</span>
        {/if}
       </div>
       <Button variant="ghost" size="xs" class="text-[11px] h-6 px-2 text-muted-foreground hover:text-black" onclick={testSendSimulated} disabled={busy === 'sim-test'}>
        Simulate Scale
       </Button>
      </div>
     </div>
    </div>
   {/each}
  </div>
 {/if}
</section>

<section class={card}>
 <div class="grid gap-0.5">
  <h3 class="font-semibold">Printing Layout Structures</h3>
  <p class="label">Layout structures for receipts, tags, and tax invoices. The built-in Best PDF layout matches the frontend tax invoice and estimate UI.</p>
 </div>
 <div class="overflow-x-auto rounded-md border">
  <Table.Root>
   <Table.Header><Table.Row><Table.Head>Name</Table.Head><Table.Head>Prints</Table.Head><Table.Head>Paper</Table.Head><Table.Head class="text-right">Elements</Table.Head><Table.Head>Structure</Table.Head></Table.Row></Table.Header>
   <Table.Body>
    {#each layouts as l (l.id)}
     {@const isBestPdf = l.id === 'preset-invoice-pdf-best' || l.id === 'preset-invoice-a4'}
     <Table.Row class={isBestPdf ? 'bg-muted/15' : ''}>
      <Table.Cell class="font-medium">
       <span class="flex items-center gap-1.5">
        {l.name}
        {#if l.id === 'preset-invoice-pdf-best'}
         <Badge class="bg-black text-white text-[10px]">Best PDF for UI</Badge>
        {/if}
        {#if l.isDefault}<Badge variant="secondary">Default</Badge>{/if}
        {#if l.preset}<Badge variant="outline">Built in</Badge>{/if}
       </span>
      </Table.Cell>
      <Table.Cell>{typeName[l.type] ?? l.type}</Table.Cell>
      <Table.Cell class="whitespace-nowrap capitalize">{l.paper} · {size(l)}</Table.Cell>
      <Table.Cell class="text-right tabular-nums">{l.elements?.length ?? 0}</Table.Cell>
      <Table.Cell>
       <Button variant="ghost" size="xs" class="h-6 text-[11px] px-2 text-muted-foreground hover:text-black" onclick={() => previewLayout = l}>
        <FileText class="size-3 mr-1" />
        View Structure
       </Button>
      </Table.Cell>
     </Table.Row>
    {:else}
     <Table.Row><Table.Cell colspan={5} class="label text-center">{loading ? 'Loading…' : 'No layouts'}</Table.Cell></Table.Row>
    {/each}
   </Table.Body>
  </Table.Root>
 </div>

 {#if previewLayout}
  <div class="mt-3 rounded-lg border bg-muted/20 p-4">
   <div class="flex items-center justify-between pb-2 border-b">
    <div>
     <span class="text-sm font-semibold">{previewLayout.name} &bull; Layout Structure</span>
     <p class="text-xs text-muted-foreground">{previewLayout.widthMm} × {previewLayout.heightMm || 'continuous'} mm &bull; {previewLayout.elements?.length || 0} Draggable Canvas Elements</p>
    </div>
    <Button variant="outline" size="sm" class="h-7 text-xs" onclick={() => previewLayout = null}>Close</Button>
   </div>

   <div class="mt-3 grid gap-2 sm:grid-cols-3 max-h-64 overflow-y-auto">
    {#each (previewLayout.elements || []) as elem (elem.id)}
     <div class="rounded border bg-white p-2 text-xs">
      <div class="flex items-center justify-between font-mono text-[10px] text-muted-foreground">
       <span class="uppercase font-semibold text-black">{elem.type}</span>
       <span>{elem.x.toFixed(1)}, {elem.y.toFixed(1)} mm</span>
      </div>
      <div class="font-medium text-black truncate mt-1">
       {elem.label || elem.field || elem.value || elem.id}
      </div>
      <div class="text-[10px] text-muted-foreground mt-0.5">
       W: {elem.width}mm &bull; H: {elem.height}mm {elem.fontSize ? `&bull; ${elem.fontSize}pt` : ''}
      </div>
     </div>
    {/each}
   </div>
  </div>
 {/if}
</section>
