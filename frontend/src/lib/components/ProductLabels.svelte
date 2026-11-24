<script lang="ts">
 import { onDestroy, untrack } from 'svelte';
 import QRCode from 'qrcode';
 import { Box, FileDown, ImagePlus, Plus, Printer, Scale, Tag, Trash2, X, Zap } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Badge } from '$lib/components/ui/badge';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import * as Table from '$lib/components/ui/table';
 import Combobox from './Combobox.svelte';
 import { controlDevicePort, listenDeviceInput } from '$lib/api';
 import { instantOff, instantPrint, printInBrowser } from '$lib/printroute';
 import { getLabelSize, labelPresets, marginFor, setLabelSize } from '$lib/labels';
 import { labelCode } from '$lib/scan';
 import { beep } from '$lib/tone';
 import { hasFeature, isImitation, percent, settingsOf, unitOf, toUnit, fromUnit, unitStep, unitWeight, type DeviceInput, type ERPRecord, type PrintingDevice } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import type { ProductLabelSpec } from '$lib/pdf';
 // Generate barcodes (a product's page → More): labels for products, a table of them, printed together or each at once.
 //  - With weight: the gross weight comes from the scale on the port AnnexOne Desktop opened (or is typed), less the bag weight,
 //    is the net weight; the label carries the touch and the net weight in its code (scan.ts labelCode), so scanning it on a bill
 //    fills the line. When the scale shows the same weight "steady" readings in a row, the label is added by itself, and with
 //    "Print each at once" sent to AnnexOne Desktop's label printer.
 //  - Without weight: the code, name and QR code only (touch and size if chosen), as many copies as asked.
 //  - Box: one code for a box of so many pieces (12 rings): scanning it on a bill takes 12 pieces. Nothing of a label is stored;
 //    what it holds is in its code.
 // A symbol, short text or a small image (a hallmark, the shop's mark), prints in the label's top corner.
 let { open = $bindable(false), product, store }: { open?: boolean; product: ERPRecord; store: WorkspaceStore } = $props();
 type Mode = 'weight' | 'plain' | 'box';
 type Row = { key: string; productId: string; name: string; code: string; metal: string; touchBps: number; grossMg: number; bagMg: number; netMg: number; size: string; pieces: number; copies: number; mode: Mode };
 // What the form remembers in this browser between labels and visits: the way of labelling and the scale's rules.
 const prefsKey = 'annexprime-label-maker';
 type Prefs = { mode: Mode; bag: number; steady: number; auto: boolean; autoPrint: boolean; symbolText: string; symbolImage: string; showTouch: boolean; showSize: boolean; boxOf: number };
 const loadPrefs = (): Prefs => { const base: Prefs = { mode: 'weight', bag: 0, steady: 3, auto: false, autoPrint: false, symbolText: '', symbolImage: '', showTouch: true, showSize: true, boxOf: 12 }; try { return { ...base, ...JSON.parse(localStorage.getItem(prefsKey) || '{}') }; } catch { return base; } };
 let prefs = $state<Prefs>(loadPrefs());
 $effect(() => { const p = $state.snapshot(prefs); try { localStorage.setItem(prefsKey, JSON.stringify(p)); } catch { /* no storage, or the image is too big for it */ } });

 let products = $derived(store.records.filter(r => r.kind === 'products'));
 let productId = $state('');
 $effect(() => { if (open && !productId) productId = product.id; });
 let picked = $derived(products.find(p => p.id === productId) ?? product);
 let settings = $derived(settingsOf(store.company));
 let imit = $derived(isImitation(settings, picked.metal));
 let wUnit = $derived(unitOf(settings, picked.metal));
 let options = $derived(products.map(p => ({ value: p.id, label: `${p.name} · ${p.metal}`, hint: `${p.code}${p.stocks.length ? ' · ' + p.stocks.map(s => s.touchBps ? percent(s.touchBps) : '').filter(Boolean).join(', ') : ''}`, text: `${p.name} ${p.code} ${p.qrCode}`, exact: [p.qrCode, p.code].filter(Boolean) })));
 // Touch: one the product holds stock at, or typed; none on an imitation metal.
 let touches = $derived(imit ? [] : [...new Set(picked.stocks.map(s => s.touchBps).filter(Boolean))].sort((a, b) => b - a));
 let touch = $state<number | undefined>();
 // A product picked starts at the highest touch it holds stock at; refreshed records (a new object, same product) leave a typed touch alone.
 let pickedId = $derived(picked.id);
 $effect(() => { void pickedId; untrack(() => { touch = touches[0] ? touches[0] / 100 : undefined; }); });
 let gross = $state<number | undefined>();
 let size = $state('');
 let copies = $state(1);
 let touchBps = $derived(imit ? 0 : Math.round((touch || 0) * 100));
 let grossMg = $derived(fromUnit(gross, wUnit));
 let bagMg = $derived(fromUnit(prefs.bag || undefined, wUnit));
 let netMg = $derived(Math.max(0, grossMg - bagMg));
 const w = (mg: number) => unitWeight(mg, wUnit);
 const code = (r: Pick<Row, 'code' | 'touchBps' | 'netMg' | 'pieces' | 'mode'>) => labelCode(r.code, { touchBps: r.mode === 'plain' && !prefs.showTouch ? 0 : r.touchBps, weightMg: r.mode === 'weight' ? r.netMg : 0, pieces: r.mode === 'box' ? r.pieces : 0 });
 function linesOf(r: Row): string[] {
  const out = [r.code];
  if (r.touchBps && (r.mode !== 'plain' || prefs.showTouch)) out.push(`Touch ${percent(r.touchBps)}`);
  if (r.mode === 'weight') { out.push(`G ${w(r.grossMg)}${r.bagMg ? ` · Bag ${w(r.bagMg)}` : ''}`); out.push(`Net ${w(r.netMg)}`); }
  if (r.mode === 'box') out.push(`Box of ${r.pieces} pcs`);
  if (r.size && (r.mode !== 'plain' || prefs.showSize)) out.push(`Size ${r.size}`);
  return out;
 }
 const specOf = (r: Row): ProductLabelSpec => ({ qr: code(r), name: r.name, lines: linesOf(r), copies: r.copies, symbol: prefs.symbolImage ? { image: prefs.symbolImage } : prefs.symbolText.trim() ? { text: prefs.symbolText.trim() } : undefined });
 // The label being made now, as it would print.
 let draft = $derived<Row>({ key: 'draft', productId: picked.id, name: picked.name, code: picked.qrCode || picked.code, metal: picked.metal, touchBps, grossMg, bagMg, netMg, size: size.trim(), pieces: Math.max(1, Math.round(prefs.boxOf || 1)), copies: prefs.mode === 'weight' ? 1 : Math.max(1, Math.round(copies || 1)), mode: prefs.mode });
 let problem = $derived(!picked.id ? 'Pick a product' : !imit && draft.mode === 'weight' && !touchBps ? 'Pick or type a touch' : touchBps > 10000 ? 'A touch is up to 100%' : draft.mode === 'weight' && netMg <= 0 ? 'The net weight must be more than zero' : '');
 let preview = $state('');
 $effect(() => { const text = code(draft); void QRCode.toDataURL(text, { width: 200, margin: 1 }).then(u => preview = u).catch(() => preview = ''); });

 let rows = $state<Row[]>([]);
 let label = $state(getLabelSize('product'));
 function setSize(name: string) { const p = labelPresets.find(x => x.name === name); if (!p) return; label = { w: p.w, h: p.h, m: marginFor(p.w, p.h) }; setLabelSize('product', label); }
 let presetName = $derived(labelPresets.find(p => p.w === label.w && p.h === label.h)?.name ?? `${label.w} × ${label.h} mm`);

 // Instant Print: AnnexOne Desktop's label printer (Settings → Printing & I/O Devices → Labels).
 let instantReason = $derived(instantOff(store.printingDevices));
 let busy = $state(false);
 async function build(list: Row[]) { const { buildProductLabelsPDF } = await import('$lib/pdf'); return buildProductLabelsPDF(list.map(specOf), label); }
 async function instant(list: Row[], quiet = false) {
  if (!list.length) return;
  try { const msg = await instantPrint(store.company, product, () => build(list), list.length === 1 ? `Label · ${list[0].name}` : `${list.reduce((n, r) => n + r.copies, 0)} labels`, 1); if (!quiet) toast.success(msg); }
  catch (e) { toast.error((e as Error).message || 'Could not send the labels to the printer'); }
 }
 async function run(what: 'print' | 'pdf' | 'instant', list = rows) {
  if (!list.length) { toast.error('Add a label to the table first'); return; }
  busy = true;
  try { if (what === 'instant') await instant(list); else { const { document, filename } = await build(list); if (what === 'pdf') document.save(filename); else printInBrowser(document, filename); } }
  catch (e) { toast.error((e as Error).message); } finally { busy = false; }
 }
 function add(auto = false) {
  if (problem) { if (!auto) toast.error(problem); return; }
  const row = { ...draft, key: crypto.randomUUID() };
  rows.push(row);
  if (auto) beep();
  if (auto && prefs.autoPrint) { if (instantReason) toast.error(`Not printed: Instant Print is off (${instantReason})`); else void instant([row], true); }
  if (prefs.mode !== 'weight') size = '';
 }
 function remove(key: string) { rows = rows.filter(r => r.key !== key); }

 // The scale: readings from the port AnnexOne Desktop has open, live while this window is.
 let live = $state<number | null>(null);
 let streamOn = $state(false);
 let follow = $state(true);
 let recent: number[] = [];
 let armed = true, lastAdded = -1;
 const readMg = (d: DeviceInput) => { const n = typeof d.numericValue === 'number' && !isNaN(d.numericValue) ? d.numericValue : parseFloat(d.trimmedValue); return isNaN(n) ? null : Math.round(n * (d.unit?.toLowerCase() === 'kg' ? 1000000 : 1000)); };
 function heard(d: DeviceInput) {
  const mg = readMg(d);
  if (mg === null) return;
  live = mg;
  if (prefs.mode !== 'weight') return;
  if (follow) gross = toUnit(Math.max(0, mg), wUnit);
  const steady = Math.max(2, Math.min(20, Math.round(prefs.steady || 3)));
  recent = [...recent, mg].slice(-steady);
  // Once a label is added at a weight, the next waits for the scale to change (the piece lifted off, the next put on).
  if (!armed && mg !== lastAdded) armed = true;
  if (prefs.auto && armed && mg > bagMg && recent.length >= steady && recent.every(x => x === mg)) { armed = false; lastAdded = mg; add(true); }
 }
 let stop: (() => void) | null = null;
 $effect(() => { if (!open || !hasFeature('printing')) return; stop = listenDeviceInput(heard, c => streamOn = c); return () => { stop?.(); stop = null; }; });
 onDestroy(() => stop?.());
 let scales = $derived(store.printingDevices.filter(d => d.connected && d.online && (d.ports?.length || d.portConfig?.port)));
 let openPort = $derived(scales.find(d => d.portConfig?.open));
 let porting = $state(false);
 async function openScale(d: PrintingDevice) {
  porting = true;
  try { const r = await controlDevicePort(d.id, 'open', { ...(d.portConfig ?? {}), port: d.portConfig?.port || d.ports?.[0] || '', baudRate: d.portConfig?.baudRate || 9600, unit: d.portConfig?.unit || 'g' }); toast.success(r.message || 'Port opened'); await store.loadPrintingDevices(); }
  catch (e) { toast.error((e as Error).message); } finally { porting = false; }
 }

 // The symbol's image is kept small (96 px), as it prints a few millimetres wide and lives in this browser's storage.
 async function pickImage(e: Event & { currentTarget: HTMLInputElement }) {
  const file = e.currentTarget.files?.[0]; e.currentTarget.value = '';
  if (!file) return;
  try {
   const bitmap = await createImageBitmap(file), k = Math.min(1, 96 / Math.max(bitmap.width, bitmap.height));
   const canvas = Object.assign(document.createElement('canvas'), { width: Math.max(1, Math.round(bitmap.width * k)), height: Math.max(1, Math.round(bitmap.height * k)) });
   const g = canvas.getContext('2d')!; g.fillStyle = '#fff'; g.fillRect(0, 0, canvas.width, canvas.height); g.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
   prefs.symbolImage = canvas.toDataURL('image/png'); prefs.symbolText = '';
  } catch { toast.error('That image could not be read. Pick a PNG or JPEG.'); }
 }
 function keys(e: KeyboardEvent) { if (e.key === 'Enter' && (e.target as HTMLElement).tagName === 'INPUT' && (e.target as HTMLElement).getAttribute('role') !== 'combobox') { e.preventDefault(); add(); } }
 let total = $derived(rows.reduce((n, r) => n + r.copies, 0));
</script>

<Dialog.Root bind:open>
 <Dialog.Content class="max-h-[94vh] overflow-y-auto sm:max-w-5xl">
  <Dialog.Header>
   <Dialog.Title class="flex items-center gap-2"><Tag class="size-5"/>Generate barcodes</Dialog.Title>
   <Dialog.Description>Make labels for any product, check them in the table, then print them together. The QR code is the product’s code with what the label holds, so scanning it on a bill fills the line.</Dialog.Description>
  </Dialog.Header>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="grid gap-4" onkeydown={keys}>
   <ToggleGroup.Root type="single" variant="outline" value={prefs.mode} onValueChange={v => { if (v) prefs.mode = v as Mode; }} class="flex-wrap justify-start" aria-label="What the label holds">
    <ToggleGroup.Item value="weight" class="px-3"><Scale/>With weight</ToggleGroup.Item>
    <ToggleGroup.Item value="plain" class="px-3"><Tag/>Without weight</ToggleGroup.Item>
    <ToggleGroup.Item value="box" class="px-3"><Box/>Box of pieces</ToggleGroup.Item>
   </ToggleGroup.Root>

   <div class="grid gap-4 lg:grid-cols-[1fr_16rem]">
    <div class="grid content-start gap-3">
     <div class="grid gap-3 sm:grid-cols-[1fr_10rem]">
      <div class="field"><span class="label">Product</span><Combobox label="Product" placeholder="Name, code or QR code" {options} bind:value={productId}/></div>
      {#if !imit}<label class="field"><span class="label">Touch (%)</span><Input type="number" min="0.01" max="100" step="0.01" list="label-touches" bind:value={touch}/><datalist id="label-touches">{#each touches as t (t)}<option value={t / 100}></option>{/each}</datalist></label>{/if}
     </div>
     {#if touches.length > 1}<div class="flex flex-wrap items-center gap-1.5"><span class="label">In stock at:</span>{#each touches as t (t)}<Button type="button" size="sm" variant={touchBps === t ? 'default' : 'outline'} class="h-7 tabular-nums" onclick={() => touch = t / 100}>{percent(t)}</Button>{/each}</div>{/if}

     {#if prefs.mode === 'weight'}
      <div class="grid gap-3 rounded-md border p-3">
       <div class="flex flex-wrap items-center gap-2">
        <Scale class="size-4"/><span class="font-medium">Scale</span>
        {#if !hasFeature('printing')}<span class="label">The scale reads through AnnexOne Desktop, which your plan leaves out. Type the weight.</span>
        {:else if openPort}<Badge variant="outline" class="border-emerald-300 text-emerald-700">Port {openPort.portConfig?.port} open · {openPort.name}</Badge>
        {:else if scales.length}<Button type="button" size="sm" variant="outline" disabled={porting} onclick={() => openScale(scales[0])}>{porting ? 'Opening…' : `Open the scale port on ${scales[0].name}`}</Button>
        {:else}<span class="label">No AnnexOne Desktop computer with a port is online. Type the weight, or set the scale up under Settings → Printing &amp; I/O Devices.</span>{/if}
        {#if hasFeature('printing')}<span class="label ml-auto tabular-nums">{streamOn ? (live === null ? 'Waiting for a reading…' : `Reading ${w(live)}`) : 'Connecting…'}</span>{/if}
       </div>
       <div class="grid grid-cols-3 gap-3">
        <label class="field"><span class="label">Gross ({wUnit})</span><Input type="number" min="0" step={unitStep(wUnit)} bind:value={gross} oninput={() => follow = false}/></label>
        <label class="field"><span class="label">Bag ({wUnit})</span><Input type="number" min="0" step={unitStep(wUnit)} bind:value={prefs.bag}/></label>
        <div class="field"><span class="label">Net ({wUnit})</span><div class="flex h-9 items-center rounded-md bg-muted px-2.5 font-medium tabular-nums">{w(netMg)}</div></div>
       </div>
       <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
        <label class="flex items-center gap-2"><input type="checkbox" bind:checked={follow}/>Gross follows the scale</label>
        <label class="flex items-center gap-2"><input type="checkbox" bind:checked={prefs.auto}/>Add by itself when steady for</label>
        <Input type="number" min="2" max="20" step="1" class="h-8 w-16" aria-label="Steady readings in a row" bind:value={prefs.steady}/><span class="label -ml-2">readings</span>
        <label class={['flex items-center gap-2', !prefs.auto && 'opacity-50']}><input type="checkbox" bind:checked={prefs.autoPrint} disabled={!prefs.auto}/>Print each at once</label>
       </div>
       {#if prefs.auto && prefs.autoPrint && instantReason}<p class="label text-amber-700">Instant Print is off ({instantReason}): labels are added to the table and print with Print all.</p>{/if}
      </div>
     {:else if prefs.mode === 'box'}
      <div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
       <label class="field"><span class="label">Pieces in the box</span><Input type="number" min="1" step="1" bind:value={prefs.boxOf}/></label>
       <label class="field"><span class="label">Labels</span><Input type="number" min="1" max="500" step="1" bind:value={copies}/></label>
      </div>
      <p class="label">Scanning this label on a bill takes {Math.max(1, Math.round(prefs.boxOf || 1))} pieces of {picked.name}.</p>
     {:else}
      <div class="flex flex-wrap items-end gap-x-4 gap-y-2">
       <label class="field w-28"><span class="label">Labels</span><Input type="number" min="1" max="500" step="1" bind:value={copies}/></label>
       {#if !imit}<label class="flex h-9 items-center gap-2"><input type="checkbox" bind:checked={prefs.showTouch}/>Touch</label>{/if}
       <label class="flex h-9 items-center gap-2"><input type="checkbox" bind:checked={prefs.showSize}/>Size</label>
      </div>
      <p class="label">The code, name and QR code{prefs.showTouch && !imit ? ', with the touch' : ''}; no weight, bags or net weight.</p>
     {/if}

     <div class="grid gap-3 sm:grid-cols-[10rem_1fr]">
      <label class="field"><span class="label">Size (optional)</span><Input maxlength={12} placeholder="18 in, 7" bind:value={size}/></label>
      <div class="field"><span class="label">Symbol (optional)</span>
       <div class="flex flex-wrap items-center gap-2">
        {#if prefs.symbolImage}<img src={prefs.symbolImage} alt="Symbol" class="size-9 rounded border object-contain"/><Button type="button" size="sm" variant="ghost" onclick={() => prefs.symbolImage = ''}><X data-icon="inline-start"/>Remove image</Button>
        {:else}<Input class="w-28" maxlength={6} placeholder="Text: 916" bind:value={prefs.symbolText}/><span class="label">or</span>{/if}
        <label class="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-md border px-2.5 text-sm hover:bg-muted"><ImagePlus class="size-4"/>Image<input type="file" accept="image/png,image/jpeg,image/webp" class="sr-only" onchange={pickImage}/></label>
       </div>
      </div>
     </div>
    </div>

    <!-- The label as it prints, to the shape of the label size. -->
    <div class="grid content-start gap-2">
     <span class="label">Label · {presetName}</span>
     <div class="relative flex w-full items-center gap-2 overflow-hidden rounded-md border bg-white p-2 shadow-xs" style:aspect-ratio={`${label.w} / ${label.h}`} style:flex-direction={label.w >= label.h ? 'row' : 'column'}>
      {#if preview}<img src={preview} alt="QR code" class={label.w >= label.h ? 'h-full max-w-[45%]' : 'w-[55%]'} style="image-rendering:pixelated"/>{/if}
      <div class={['min-w-0 text-[10px] leading-tight', label.w < label.h && 'text-center']}><div class="truncate text-xs font-semibold" translate="no">{draft.name}</div>{#each linesOf(draft) as t, i (i)}<div class="truncate tabular-nums" translate="no">{t}</div>{/each}</div>
      {#if prefs.symbolImage}<img src={prefs.symbolImage} alt="" class="absolute top-1.5 right-1.5 size-5 object-contain"/>{:else if prefs.symbolText.trim()}<span class="absolute top-1.5 right-1.5 text-[10px] font-bold" translate="no">{prefs.symbolText}</span>{/if}
     </div>
     <code class="label truncate" title="What the QR code holds" translate="no">{code(draft)}</code>
     <select class="select" aria-label="Label size" value={presetName} onchange={e => setSize(e.currentTarget.value)}>{#each labelPresets as p (p.name)}<option value={p.name}>{p.name}</option>{/each}{#if !labelPresets.some(p => p.name === presetName)}<option value={presetName}>{presetName}</option>{/if}</select>
     <Button onclick={() => add()} disabled={!!problem} title={problem || 'Enter adds it too'}><Plus data-icon="inline-start"/>Add to table</Button>
     {#if problem}<p class="label">{problem}.</p>{/if}
    </div>
   </div>

   <div class="grid gap-2">
    <div class="flex flex-wrap items-center gap-2"><span class="font-medium">Labels</span><Badge variant="secondary">{total}</Badge>
     <span class="ml-auto flex flex-wrap gap-2">
      <Button size="sm" variant="outline" disabled={!rows.length || busy} onclick={() => run('pdf')}><FileDown data-icon="inline-start"/>PDF</Button>
      <Button size="sm" variant="outline" disabled={!rows.length || busy} onclick={() => run('print')}><Printer data-icon="inline-start"/>Print all</Button>
      {#if !instantReason}<Button size="sm" disabled={!rows.length || busy} onclick={() => run('instant')}><Zap data-icon="inline-start"/>Instant print all</Button>{/if}
      <Button size="sm" variant="ghost" disabled={!rows.length} onclick={() => rows = []}><Trash2 data-icon="inline-start"/>Clear</Button>
     </span>
    </div>
    <div class="overflow-x-auto rounded-md border">
     <Table.Root>
      <Table.Header><Table.Row><Table.Head>#</Table.Head><Table.Head>Product</Table.Head><Table.Head>Touch</Table.Head><Table.Head class="text-right">Gross</Table.Head><Table.Head class="text-right">Bag</Table.Head><Table.Head class="text-right">Net</Table.Head><Table.Head>Size</Table.Head><Table.Head>Holds</Table.Head><Table.Head class="text-right">Labels</Table.Head><Table.Head></Table.Head></Table.Row></Table.Header>
      <Table.Body>
       {#each rows as r, i (r.key)}<Table.Row>
        <Table.Cell class="tabular-nums">{i + 1}</Table.Cell>
        <Table.Cell><div class="font-medium" translate="no">{r.name}</div><code class="label" translate="no">{code(r)}</code></Table.Cell>
        <Table.Cell class="tabular-nums">{r.touchBps ? percent(r.touchBps) : '—'}</Table.Cell>
        <Table.Cell class="text-right tabular-nums">{r.mode === 'weight' ? unitWeight(r.grossMg, unitOf(settings, r.metal)) : '—'}</Table.Cell>
        <Table.Cell class="text-right tabular-nums">{r.mode === 'weight' && r.bagMg ? unitWeight(r.bagMg, unitOf(settings, r.metal)) : '—'}</Table.Cell>
        <Table.Cell class="text-right font-medium tabular-nums">{r.mode === 'weight' ? unitWeight(r.netMg, unitOf(settings, r.metal)) : '—'}</Table.Cell>
        <Table.Cell>{r.size || '—'}</Table.Cell>
        <Table.Cell>{r.mode === 'box' ? `Box of ${r.pieces}` : r.mode === 'weight' ? 'Weighed' : 'Code only'}</Table.Cell>
        <Table.Cell class="text-right"><Input type="number" min="1" max="500" step="1" class="ml-auto h-8 w-16 text-right" aria-label={`Labels of row ${i + 1}`} bind:value={r.copies}/></Table.Cell>
        <Table.Cell class="whitespace-nowrap text-right">{#if !instantReason}<Button size="icon" variant="ghost" aria-label={`Instant print row ${i + 1}`} disabled={busy} onclick={() => run('instant', [r])}><Zap/></Button>{/if}<Button size="icon" variant="ghost" aria-label={`Remove row ${i + 1}`} onclick={() => remove(r.key)}><Trash2/></Button></Table.Cell>
       </Table.Row>
       {:else}<Table.Row><Table.Cell colspan={10} class="py-6 text-center text-muted-foreground">No labels yet. {prefs.mode === 'weight' ? 'Put a piece on the scale, or type its weight, then Add to table.' : 'Pick a product, then Add to table.'}</Table.Cell></Table.Row>{/each}
      </Table.Body>
     </Table.Root>
    </div>
   </div>
  </div>
 </Dialog.Content>
</Dialog.Root>
