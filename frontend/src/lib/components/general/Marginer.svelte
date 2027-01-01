<script lang="ts">
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { onDestroy } from 'svelte';
 import { Plus, Trash2, Copy, Star, Check, Columns3, GripVertical, ChevronUp, ChevronDown, ChevronRight, FileDown, ChevronsDownUp, ChevronsUpDown } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Textarea } from '$lib/components/ui/textarea';
 import * as Collapsible from '$lib/components/ui/collapsible';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { blankMarginer, copyMarginer, costBook, grams, marginLineCost, marginQtyText, marginRateUnit, marginTotals, marginUnits, money, moneyRate, percent, rateRupees, rateSplit, rateToMilli, uid, type ERPRecord, type MarginLine, type MarginUnit, type Marginer } from '$lib/types';
 import { withPDF } from '$lib/waiting.svelte';
 // The product marginer: cost estimates of one product in versions, as in Annex Enterprise's cost estimator. Each version prices its
 // cost lines (by weight, or pieces × weight) in groups, adds material and other costs, and quotes a cash and a debit price with their
 // margins, each without and with GST. One version is primary. A version can start blank, as a copy of another, or as a copy from another product.
 // Groups and lines move by dragging their handle (a line also into another group), or with the arrows on a touch screen.
 // Auto-save (on unless turned off in this browser) saves a moment after each change.
 // The result reads top down for anyone: four answer figures, the groups to edit (each folds away), the other costs and margins,
 // then the cost sheet: cost group by group (each opens to its lines) and the cash and debit price worked out step by step.
 // Colours are the same everywhere, PDF included: cost red, cash price blue, debit price violet, profit green, GST amber, metal brown.
 let { product, records, store, writable }: { product: ERPRecord; records: ERPRecord[]; store: WorkspaceStore; writable: boolean } = $props();
 // The editor keeps rupees, units and percents as typed; saving turns them into paise, thousandths and hundredths of a percent.
 type EditLine = { id: string; kind: MarginLine['kind']; name: string; pieces?: number; qty?: number; unit: MarginUnit; rate?: number; credit?: number; days?: number };
 type EditGroup = { id: string; name: string; lines: EditLine[] };
 type Edit = { id: string; name: string; primary: boolean; notes: string; updatedAt: string; material?: number; other?: number; cash?: number; debit?: number; gst?: number; ppk?: number; groups: EditGroup[] };
 const n = (v: number | undefined, by: number) => Math.round((Number(v) || 0) * by);
 const toEdit = (m: Marginer): Edit => ({ id: m.id, name: m.name, primary: m.primary, notes: m.notes, updatedAt: m.updatedAt, material: m.materialPaise / 100, other: m.otherPaise / 100, cash: m.cashMarginBps / 100, debit: m.debitMarginBps / 100, gst: m.gstBps / 100, ppk: m.piecesPerKg || undefined,
  groups: m.groups.map(g => ({ id: g.id, name: g.name, lines: g.lines.map(l => ({ id: l.id, kind: l.kind, name: l.name, pieces: l.kind === 'piece' ? l.pieces / 1000 : undefined, qty: l.qty ? l.qty / 1000 : undefined, unit: l.unit, rate: rateRupees(l.ratePaise, l.rateMilli) || undefined, credit: rateRupees(l.creditPaise, l.creditMilli) || undefined, days: l.days || undefined })) })) });
 const toApi = (e: Edit): Marginer => ({ id: e.id, name: e.name.trim(), primary: e.primary, notes: e.notes, updatedAt: e.updatedAt, materialPaise: n(e.material, 100), otherPaise: n(e.other, 100), cashMarginBps: n(e.cash, 100), debitMarginBps: n(e.debit, 100), gstBps: n(e.gst, 100), piecesPerKg: n(e.ppk, 1),
  groups: e.groups.map(g => ({ id: g.id, name: g.name, lines: g.lines.map(l => { const rate = rateSplit(l.rate), credit = rateSplit(l.credit); return { id: l.id, kind: l.kind, name: l.name.trim(), pieces: l.kind === 'piece' ? n(l.pieces, 1000) : 0, qty: n(l.qty, 1000), unit: l.unit, ratePaise: rate.paise, rateMilli: rate.milli, creditPaise: credit.paise, creditMilli: credit.milli, days: n(l.days, 1) }; }) })) });
 const savedList = () => (product.marginers ?? []).map(toEdit);
 let versions = $state<Edit[]>(savedList());
 let active = $state(versions.find(v => v.primary)?.id ?? versions[0]?.id ?? '');
 let v = $derived(versions.find(x => x.id === active));
 let apiList = $derived(versions.map(toApi));
 // The open version as the API holds it, and its quote.
 let current = $derived(v ? toApi(v) : null);
 let totals = $derived(current ? marginTotals(current) : null);
 // Unsaved: what the editor holds differs from the product's saved versions (their saved times aside).
 const shape = (list: Marginer[]) => JSON.stringify(list.map(m => ({ ...m, updatedAt: '' })));
 let dirty = $derived(shape(apiList) !== shape(savedList().map(toApi)));
 // failed: the estimates as they were when a save failed; auto-save waits for the next change instead of trying them again and again.
 let failed = $state(''); let busy = $state(false); let error = $state(''); let comparing = $state(false); let savedAt = $state('');
 // Copy from another product: its versions, by product.
 let sources = $derived(records.filter(p => p.kind === 'products' && p.id !== product.id && p.marginers?.length));
 let sourceId = $state(''); let sourceVersion = $state('');
 let source = $derived(sources.find(p => p.id === sourceId));
 // The cost book: a line named like one priced before (on any product) fills its rates.
 let book = $derived(costBook(records));
 const nextName = () => { let i = versions.length + 1; while (versions.some(x => x.name === `Version ${i}`)) i++; return `Version ${i}`; };
 function add(m: Marginer) { const e = toEdit(m); e.primary = !versions.length; versions.push(e); active = e.id; comparing = false; }
 function duplicate() { if (v) add(copyMarginer(toApi(v), `${v.name} copy`)); }
 function copyFrom() { const m = source?.marginers?.find(x => x.id === sourceVersion); if (!m || !source) return; add(copyMarginer(m, `${source.name} · ${m.name}`)); sourceId = ''; sourceVersion = ''; }
 function remove() { const i = versions.findIndex(x => x.id === active); if (i < 0) return; const was = versions[i].primary; versions.splice(i, 1); if (was && versions[0]) versions[0].primary = true; active = versions[0]?.id ?? ''; }
 function makePrimary() { for (const x of versions) x.primary = x.id === active; }
 function addLine(g: EditGroup, kind: MarginLine['kind']) { g.lines.push({ id: uid(), kind, name: '', unit: kind === 'piece' ? 'pieces' : 'grams', pieces: kind === 'piece' ? 1 : undefined }); folded[g.id] = false; }
 function fill(l: EditLine) { const hit = book.get(l.name.trim().toLowerCase())?.line; if (!hit || l.rate) return; l.kind = hit.kind; l.unit = hit.unit; l.rate = rateRupees(hit.ratePaise, hit.rateMilli); l.credit = rateRupees(hit.creditPaise, hit.creditMilli) || undefined; l.days = hit.days || undefined; }
 const lineAmount = (l: EditLine, credit = false) => { const q = l.kind === 'piece' ? (l.qty ? (l.pieces || 0) * l.qty : (l.pieces || 0)) : (l.qty || 0); return Math.round(q * rateToMilli(credit && l.credit ? l.credit : l.rate) / 10); };

 // Folding: a group in the editor hides its lines (folded), and a group of the cost sheet opens to its lines (opened). By group ID, this visit only.
 let folded = $state<Record<string, boolean>>({});
 let opened = $state<Record<string, boolean>>({});
 let allFolded = $derived(!!v?.groups.length && v.groups.every(g => folded[g.id]));
 let allOpened = $derived(!!v?.groups.length && v.groups.every(g => opened[g.id]));
 const foldAll = (to: boolean) => { for (const g of v?.groups ?? []) folded[g.id] = to; };
 const openAll = (to: boolean) => { for (const g of v?.groups ?? []) opened[g.id] = to; };

 // Drag and drop: a group by its handle onto another group; a line by its handle onto another line (it takes that place) or onto a
 // group (it goes last there). The arrows move one step, for touch screens and keyboards.
 type Drag = { group: number; line?: number };
 let drag = $state<Drag | null>(null); let over = $state('');
 function moveGroup(from: number, to: number) { if (!v || from === to || to < 0 || to >= v.groups.length) return; const [g] = v.groups.splice(from, 1); v.groups.splice(to, 0, g); }
 function moveLine(from: Drag, toGroup: number, toLine?: number) {
  if (!v || from.line === undefined) return;
  const src = v.groups[from.group].lines, dst = v.groups[toGroup].lines;
  let at = toLine ?? dst.length;
  if (toGroup === from.group && at > from.line) at--;
  const [l] = src.splice(from.line, 1);
  dst.splice(Math.min(at, dst.length), 0, l);
 }
 function stepLine(gi: number, li: number, by: -1 | 1) {
  if (!v) return; const g = v.groups[gi];
  if (li + by >= 0 && li + by < g.lines.length) { const [l] = g.lines.splice(li, 1); g.lines.splice(li + by, 0, l); return; }
  // Past the first or last line it goes on into the group before or after.
  const next = v.groups[gi + by]; if (!next) return; const [l] = g.lines.splice(li, 1); if (by < 0) next.lines.push(l); else next.lines.unshift(l);
 }
 const start = (e: DragEvent, d: Drag) => { drag = d; e.dataTransfer?.setData('text/plain', d.line === undefined ? `group ${d.group}` : `line ${d.group}.${d.line}`); if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move'; };
 const end = () => { drag = null; over = ''; };
 function enter(e: DragEvent, key: string, accepts: boolean) { if (!drag || !accepts) return; e.preventDefault(); if (e.dataTransfer) e.dataTransfer.dropEffect = 'move'; over = key; }
 function dropOnGroup(e: DragEvent, gi: number) { if (!drag) return; e.preventDefault(); if (drag.line === undefined) moveGroup(drag.group, gi); else moveLine(drag, gi); end(); }
 function dropOnLine(e: DragEvent, gi: number, li: number) { if (!drag || drag.line === undefined) return; e.preventDefault(); e.stopPropagation(); moveLine(drag, gi, li); end(); }

 function check() {
  if (versions.some(x => !x.name.trim())) return 'Give every version a name.';
  if (apiList.some(m => Object.values(m).some(x => typeof x === 'number' && (x < 0 || !Number.isSafeInteger(x))) || m.groups.some(g => g.lines.some(l => [l.qty, l.pieces, l.ratePaise, l.creditPaise, l.days].some(x => x < 0 || !Number.isSafeInteger(x)))))) return 'Costs, rates, margins and quantities cannot be negative.';
  return '';
 }
 async function save(quiet = false) {
  error = check(); if (error || !dirty) return;
  busy = true;
  try { const reply = await store.saveMarginers(product, apiList); savedAt = new Intl.DateTimeFormat('en-IN', { hour: '2-digit', minute: '2-digit' }).format(new Date()); if (!quiet) toast.success(reply.message); }
  catch (e) { error = (e as Error).message; failed = shape(apiList); } finally { busy = false; }
 }
 // Auto-save: a change saves 1.5 seconds after typing stops; one save at a time, and a change made meanwhile saves after it.
 const autoKey = 'annexprime-marginer-autosave';
 let auto = $state((() => { try { return localStorage.getItem(autoKey) !== 'off'; } catch { return true; } })());
 $effect(() => { try { localStorage.setItem(autoKey, auto ? 'on' : 'off'); } catch { /* no storage */ } });
 let timer: ReturnType<typeof setTimeout> | undefined;
 $effect(() => {
  const due = shape(apiList) !== failed && auto && writable && dirty && !busy && !drag; void apiList;
  clearTimeout(timer);
  if (due) timer = setTimeout(() => void save(true), 1500);
 });
 // Leaving the page saves what auto-save had not saved yet.
 onDestroy(() => { clearTimeout(timer); if (auto && writable && dirty && !busy && !check()) void store.saveMarginers(product, apiList).catch(() => toast.error('The last marginer changes could not be saved')); });

 // PDF: the open version, or every version (a table side by side, then each on its own page). Unsaved changes print as shown.
 let exporting = $state<'' | 'one' | 'all'>('');
 async function pdf(which: 'one' | 'all') {
  const list = which === 'all' ? apiList : current ? [current] : [];
  exporting = which;
  try { await withPDF(`estimate:${product.id}`, m => m.exportMarginerPDF(product, list, store.company)); }
  catch (e) { toast.error((e as Error).message); } finally { exporting = ''; }
 }

 type Totals = ReturnType<typeof marginTotals>;
 // The comparison: one row per figure, coloured like the cost sheet.
 const rows: [string, (t: Totals, m: Marginer) => string, string][] = [
  ['Cost lines', t => money(t.linesPaise), ''], ['Material cost', (_, m) => money(m.materialPaise), ''], ['Other cost', (_, m) => money(m.otherPaise), ''],
  ['Total cost', t => money(t.costPaise), 'font-semibold text-rose-700'],
  ['Cash margin (profit)', (t, m) => `${percent(m.cashMarginBps)} · ${money(t.cashProfit)}`, 'text-emerald-700'],
  ['Cash price without GST', t => money(t.cashBeforeGst), ''], ['Cash price with GST', t => money(t.cashPrice), 'font-semibold text-blue-700'],
  ['Cost on credit', t => money(t.creditCostPaise), ''], ['Debit margin (profit)', (t, m) => `${percent(m.debitMarginBps)} · ${money(t.debitProfit)}`, 'text-emerald-700'],
  ['Debit price without GST', t => money(t.debitBeforeGst), ''], ['Debit price with GST', t => money(t.debitPrice), 'font-semibold text-violet-700'],
  ['GST', (_, m) => percent(m.gstBps), 'text-amber-700'], ['Metal weight', t => t.mg ? grams(t.mg) : '—', 'text-amber-900'], ['Days', t => String(t.days), ''],
  ['Cash per piece with GST', t => t.pieceCash ? money(t.pieceCash) : '—', ''],
 ];
 // The two price cards: cost, plus the margin (the profit), equals the price without GST; plus GST, the price with GST.
 type Price = { title: string; tone: string; edge: string; costLabel: string; cost: number; marginBps: number; profit: number; before: number; gst: number; price: number; pieceBefore: number; piece: number };
 let prices = $derived<Price[]>(current && totals ? [
  { title: 'Cash price', tone: 'text-blue-700', edge: 'border-t-blue-600', costLabel: 'Cost', cost: totals.costPaise, marginBps: current.cashMarginBps, profit: totals.cashProfit, before: totals.cashBeforeGst, gst: totals.cashGst, price: totals.cashPrice, pieceBefore: totals.pieceCashBeforeGst, piece: totals.pieceCash },
  { title: 'Debit price', tone: 'text-violet-700', edge: 'border-t-violet-600', costLabel: 'Cost on credit rates', cost: totals.creditCostPaise, marginBps: current.debitMarginBps, profit: totals.debitProfit, before: totals.debitBeforeGst, gst: totals.debitGst, price: totals.debitPrice, pieceBefore: totals.pieceDebitBeforeGst, piece: totals.pieceDebit }] : []);
 const lines = (k: number) => `${k} ${k === 1 ? 'line' : 'lines'}`;
</script>

{#snippet figure(label: string, value: string, tone: string, hint: string)}
 <div class="rounded-lg border bg-white px-3 py-2.5"><div class="label">{label}</div><div {@attach fit} class={['text-lg font-semibold tabular-nums', tone]}>{value}</div><div class="label truncate">{hint}</div></div>
{/snippet}

{#snippet priceCard(p: Price)}
 <dl class={['grid content-start gap-1.5 rounded-lg border border-t-4 bg-white p-3 text-sm', p.edge]}>
  <h4 class={['mb-1 font-semibold', p.tone]}>{p.title}</h4>
  <div class="sum-row"><dt>{p.costLabel}</dt><dd class="text-rose-700">{money(p.cost)}</dd></div>
  <div class="sum-row"><dt>+ Margin {percent(p.marginBps)} <span class="label">(your profit)</span></dt><dd class="font-medium text-emerald-700">{money(p.profit)}</dd></div>
  <div class="sum-row border-t pt-1.5 font-medium"><dt>= Price without GST</dt><dd>{money(p.before)}</dd></div>
  <div class="sum-row"><dt>+ GST {percent(current?.gstBps ?? 0)}</dt><dd class="text-amber-700">{money(p.gst)}</dd></div>
  <div class={['sum-row border-t pt-1.5 text-base font-semibold', p.tone]}><dt>= Price with GST</dt><dd>{money(p.price)}</dd></div>
  {#if p.piece}<div class="sum-row mt-1 rounded-md bg-muted px-2 py-1.5"><dt>Per piece</dt><dd>{money(p.pieceBefore)} <span class="label">+ GST =</span> <span class={['font-semibold', p.tone]}>{money(p.piece)}</span></dd></div>{/if}
 </dl>
{/snippet}

<div class="grid min-w-0 gap-4">
 <div class="flex flex-wrap items-center gap-2" role="tablist" aria-label="Versions">
  {#each versions as x (x.id)}{const t = $derived(marginTotals(toApi(x)))}<Button type="button" role="tab" aria-selected={x.id === active} variant={x.id === active && !comparing ? 'default' : 'outline'} size="sm" class="h-auto py-1.5" title="Cash price with GST" onclick={() => { active = x.id; comparing = false; }}>{#if x.primary}<Star class="size-3.5" aria-label="Primary"/>{/if}{x.name || 'Unnamed'}<span class="font-normal opacity-75">{money(t.cashPrice)}</span></Button>{/each}
  {#if versions.length > 1}<Button type="button" size="sm" variant={comparing ? 'default' : 'ghost'} onclick={() => comparing = !comparing}><Columns3 data-icon="inline-start"/>Compare</Button>{/if}
  {#if writable}<Button type="button" size="sm" variant="ghost" onclick={() => add(blankMarginer(nextName()))}><Plus data-icon="inline-start"/>New version</Button>{/if}
  {#if versions.length}<Button type="button" size="sm" variant="outline" class="ml-auto" disabled={!!exporting} onclick={() => pdf('all')}><FileDown data-icon="inline-start"/>{exporting === 'all' ? 'Making PDF…' : versions.length > 1 ? `PDF of all ${versions.length} versions` : 'PDF of the marginer'}</Button>{/if}
 </div>
 {#if writable && sources.length}<div class="flex flex-wrap items-end gap-2 rounded-md border bg-muted p-3"><span class="label w-full">Copy a marginer from another product</span>
  <NativeSelect class="min-w-48 flex-1 sm:flex-none" aria-label="Product" bind:value={sourceId} onchange={() => sourceVersion = source?.marginers?.find(x => x.primary)?.id ?? source?.marginers?.[0]?.id ?? ''}><option value="">Choose a product</option>{#each sources as p (p.id)}<option value={p.id}>{p.name} · {p.code}</option>{/each}</NativeSelect>
  {#if source}<NativeSelect class="min-w-40 flex-1 sm:flex-none" aria-label="Version" bind:value={sourceVersion}>{#each source.marginers ?? [] as m (m.id)}<option value={m.id}>{m.name}{m.primary ? ' (primary)' : ''} · {money(marginTotals(m).cashPrice)}</option>{/each}</NativeSelect>{/if}
  <Button type="button" size="sm" variant="outline" disabled={!sourceVersion} onclick={copyFrom}><Copy data-icon="inline-start"/>Copy here</Button></div>{/if}

 {#if comparing}
  <div class="overflow-x-auto rounded-lg border bg-white px-2"><Table.Root class="data-table w-full"><thead><tr><th></th>{#each versions as x (x.id)}<th class="num">{x.primary ? '★ ' : ''}{x.name}</th>{/each}</tr></thead><tbody>
   {#each rows as [label, show, tone] (label)}<tr><td class={tone}>{label}</td>{#each apiList as m (m.id)}<td class={['num', tone]}>{show(marginTotals(m), m)}</td>{/each}</tr>{/each}
  </tbody></Table.Root></div>
 {:else if v && current && totals}
  <!-- The version: its name and actions. Never disabled while saving: auto-save runs while you type. -->
  <div class="flex flex-wrap items-end gap-2">
   {#if writable}<label class="field min-w-56 flex-1"><span class="label">Version name</span><Input maxlength={80} bind:value={v.name}/></label>
   {:else}<h3 class="flex-1 text-base font-semibold">{v.name}</h3>{/if}
   {#if v.primary}<span class="flex h-9 items-center gap-1.5 rounded-md bg-amber-50 px-2.5 text-xs font-medium text-amber-800"><Star class="size-3.5"/>Primary: the product's answer</span>
   {:else if writable}<Button type="button" variant="outline" onclick={makePrimary}><Star data-icon="inline-start"/>Make primary</Button>{/if}
   <Button type="button" variant="outline" disabled={!!exporting} onclick={() => pdf('one')}><FileDown data-icon="inline-start"/>{exporting === 'one' ? 'Making PDF…' : 'PDF of this version'}</Button>
   {#if writable}<Button type="button" variant="outline" onclick={duplicate}><Copy data-icon="inline-start"/>Duplicate</Button>
    <Button type="button" variant="ghost" class="text-destructive" onclick={remove}><Trash2 data-icon="inline-start"/>Delete version</Button>{/if}
  </div>

  <!-- The answer at a glance. -->
  <div class="grid grid-cols-2 gap-2 lg:grid-cols-4">
   {@render figure('Total cost', money(totals.costPaise), 'text-rose-700', 'Cost lines + material + other')}
   {@render figure('Cash price with GST', money(totals.cashPrice), 'text-blue-700', `${money(totals.cashBeforeGst)} before GST`)}
   {@render figure('Debit price with GST', money(totals.debitPrice), 'text-violet-700', `${money(totals.debitBeforeGst)} before GST`)}
   {@render figure('Cash profit', money(totals.cashProfit), 'text-emerald-700', `Debit profit ${money(totals.debitProfit)}`)}
  </div>

  <!-- The groups to edit; each folds away to its total. -->
  <div class="flex flex-wrap items-center justify-between gap-2">
   <h3 class="font-semibold">Cost groups <span class="label font-normal">· {v.groups.length} {v.groups.length === 1 ? 'group' : 'groups'}, {lines(v.groups.reduce((s, g) => s + g.lines.length, 0))}</span></h3>
   {#if v.groups.length}<Button type="button" size="sm" variant="ghost" onclick={() => foldAll(!allFolded)}>{#if allFolded}<ChevronsUpDown data-icon="inline-start"/>Show all lines{:else}<ChevronsDownUp data-icon="inline-start"/>Fold all groups{/if}</Button>{/if}
  </div>
  <datalist id="cost-book">{#each [...book.values()] as b (b.line.id)}<option value={b.line.name}>{moneyRate(b.line.ratePaise, b.line.rateMilli)} / {marginUnits[b.line.unit]}</option>{/each}</datalist>
  {#each v.groups as g, gi (g.id)}{const gt = $derived(totals.groups[gi])}
   <section class={['grid min-w-0 gap-2 rounded-lg border bg-white p-3 transition-colors', over === `g${gi}` && 'border-black bg-muted', drag?.line === undefined && drag?.group === gi && 'opacity-50']} aria-label={`Group ${g.name}`}
    ondragover={e => enter(e, `g${gi}`, !!drag && (drag.line !== undefined || drag.group !== gi))} ondragleave={() => { if (over === `g${gi}`) over = ''; }} ondrop={e => dropOnGroup(e, gi)}>
    <div class="flex flex-wrap items-center gap-2">
     <Button type="button" size="icon-sm" variant="ghost" aria-expanded={!folded[g.id]} aria-label={folded[g.id] ? `Show the lines of ${g.name}` : `Fold ${g.name}`} title={folded[g.id] ? 'Show the lines' : 'Fold the group'} onclick={() => folded[g.id] = !folded[g.id]}><ChevronRight class={['transition-transform', !folded[g.id] && 'rotate-90']}/></Button>
     {#if writable}<span class="cursor-grab text-muted-foreground active:cursor-grabbing" role="button" tabindex="-1" aria-label={`Drag group ${g.name}`} title="Drag to move the group" draggable="true" ondragstart={e => start(e, { group: gi })} ondragend={end}><GripVertical class="size-4"/></span>
      <span class="flex"><Button type="button" size="icon-sm" variant="ghost" aria-label="Move group up" disabled={gi === 0} onclick={() => moveGroup(gi, gi - 1)}><ChevronUp/></Button><Button type="button" size="icon-sm" variant="ghost" aria-label="Move group down" disabled={gi === v.groups.length - 1} onclick={() => moveGroup(gi, gi + 1)}><ChevronDown/></Button></span>
      <Input class="max-w-56 font-medium" aria-label="Group name" maxlength={80} bind:value={g.name}/>
     {:else}<span class="font-medium">{g.name || 'Group'}</span>{/if}
     <span class="label">{lines(g.lines.length)}</span>
     <span class="ml-auto flex flex-wrap items-baseline justify-end gap-x-3 gap-y-0.5 tabular-nums">
      {#if gt?.mg}<span class="text-xs text-amber-900">{grams(gt.mg)}</span>{/if}
      {#if gt?.days}<span class="label">{gt.days} days</span>{/if}
      {#if gt && gt.creditPaise !== gt.paise}<span class="label">credit {money(gt.creditPaise)}</span>{/if}
      <span class="font-semibold text-rose-700">{money(gt?.paise ?? 0)}</span>
     </span>
     {#if writable}<Button type="button" size="icon" variant="ghost" aria-label="Remove group" onclick={() => v!.groups.splice(gi, 1)}><Trash2/></Button>{/if}
    </div>
    {#if !folded[g.id]}
     <fieldset class="grid min-w-0 gap-2" disabled={!writable}>
      {#if g.lines.length}<div class="overflow-x-auto"><Table.Root class="data-table w-full min-w-[56rem]"><thead><tr>{#if writable}<th class="w-16"></th>{/if}<th>Cost</th><th class="num">Pieces</th><th class="num">Qty</th><th>Unit</th><th class="num">Rate (₹)</th><th class="num">Credit rate (₹)</th><th class="num">Days</th><th class="num">Amount</th>{#if writable}<th></th>{/if}</tr></thead><tbody>
       {#each g.lines as l, li (l.id)}<tr class={[over === `l${gi}.${li}` && 'bg-muted shadow-[inset_0_2px_0_0_black]', drag?.group === gi && drag?.line === li && 'opacity-50']} ondragover={e => { if (drag?.line !== undefined) { e.stopPropagation(); enter(e, `l${gi}.${li}`, true); } }} ondrop={e => dropOnLine(e, gi, li)}>
        {#if writable}<td class="whitespace-nowrap"><span class="inline-flex cursor-grab align-middle text-muted-foreground active:cursor-grabbing" role="button" tabindex="-1" aria-label={`Drag ${l.name || 'cost line'}`} title="Drag to move the line, also into another group" draggable="true" ondragstart={e => start(e, { group: gi, line: li })} ondragend={end}><GripVertical class="size-4"/></span><span class="inline-flex"><Button type="button" size="icon-sm" variant="ghost" aria-label="Move line up" disabled={gi === 0 && li === 0} onclick={() => stepLine(gi, li, -1)}><ChevronUp/></Button><Button type="button" size="icon-sm" variant="ghost" aria-label="Move line down" disabled={gi === v.groups.length - 1 && li === g.lines.length - 1} onclick={() => stepLine(gi, li, 1)}><ChevronDown/></Button></span></td>{/if}
        <td><Input aria-label="Cost name" list="cost-book" maxlength={120} bind:value={l.name} onchange={() => fill(l)} placeholder={l.kind === 'piece' ? 'e.g. Stone setting' : 'e.g. Casting'}/></td>
        <td class="w-24">{#if l.kind === 'piece'}<Input aria-label="Pieces" type="number" min="0" step="1" bind:value={l.pieces}/>{:else}<span class="label">—</span>{/if}</td>
        <td class="w-28"><Input aria-label={l.kind === 'piece' ? 'Weight of one piece' : 'Quantity'} type="number" min="0" step="0.001" bind:value={l.qty} placeholder={l.kind === 'piece' ? 'per piece' : ''}/></td>
        <td class="w-28"><NativeSelect class="w-full" aria-label="Unit" bind:value={l.unit}>{#each Object.entries(marginUnits) as [u, label] (u)}<option value={u}>{label}</option>{/each}</NativeSelect></td>
        <td class="w-28"><Input aria-label="Rate" type="number" min="0" step="0.001" bind:value={l.rate}/></td>
        <td class="w-28"><Input aria-label="Credit rate" type="number" min="0" step="0.001" bind:value={l.credit} placeholder="Same"/></td>
        <td class="w-20"><Input aria-label="Days" type="number" min="0" step="1" bind:value={l.days}/></td>
        <td class="num whitespace-nowrap font-medium">{money(lineAmount(l))}{#if l.credit}<div class="label font-normal">{money(lineAmount(l, true))} credit</div>{/if}</td>
        {#if writable}<td><Button type="button" size="icon" variant="ghost" aria-label="Remove cost" onclick={() => g.lines.splice(li, 1)}><Trash2/></Button></td>{/if}
       </tr>{/each}
      </tbody></Table.Root></div>{:else if drag?.line !== undefined}<p class="label rounded-md border border-dashed px-3 py-2">Drop the line here</p>{:else}<p class="label px-1">No costs in this group yet.</p>{/if}
      {#if writable}<div class="flex flex-wrap gap-2"><Button type="button" size="sm" variant="outline" onclick={() => addLine(g, 'weight')}><Plus data-icon="inline-start"/>Weight line</Button><Button type="button" size="sm" variant="outline" onclick={() => addLine(g, 'piece')}><Plus data-icon="inline-start"/>Piece line</Button></div>{/if}
     </fieldset>
    {/if}
   </section>
  {/each}
  {#if writable}<Button type="button" variant="outline" class="justify-self-start" onclick={() => v!.groups.push({ id: uid(), name: 'Other', lines: [] })}><Plus data-icon="inline-start"/>Add group</Button>{/if}

  <!-- Costs outside the groups, and the margins. -->
  <fieldset class="form-card min-w-0" disabled={!writable}>
   <div class="form-card-head"><h3>Other costs and margins</h3><p>Material and other cost add to the cost lines. The margin is your profit on the cost; GST goes on top of the price.</p></div>
   <div class="grid gap-3 sm:grid-cols-3">
    <label class="field"><span class="label">Material cost (₹)</span><Input type="number" min="0" step="0.01" bind:value={v.material}/></label>
    <label class="field"><span class="label">Other cost (₹)</span><Input type="number" min="0" step="0.01" bind:value={v.other}/></label>
    <label class="field"><span class="label">Pieces per kg</span><Input type="number" min="0" step="1" bind:value={v.ppk} placeholder="For a per-piece price"/></label>
    <label class="field"><span class="label">Cash margin (%)</span><Input type="number" min="0" max="1000" step="0.01" bind:value={v.cash}/></label>
    <label class="field"><span class="label">Debit margin (%)</span><Input type="number" min="0" max="1000" step="0.01" bind:value={v.debit}/></label>
    <label class="field"><span class="label">GST (%)</span><Input type="number" min="0" max="100" step="0.01" bind:value={v.gst} placeholder="3"/></label>
    <label class="field sm:col-span-3"><span class="label">Notes</span><Textarea maxlength={2000} rows={2} bind:value={v.notes}/></label>
   </div>
  </fieldset>

  <!-- The cost sheet: cost by group (each opens to its lines), then the two prices step by step. -->
  <section class="grid min-w-0 gap-4 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.1fr)]" aria-label="Cost sheet">
   <div class="min-w-0 overflow-hidden rounded-lg border bg-white">
    <div class="flex items-center justify-between gap-2 border-b px-3 py-2"><h4 class="font-semibold">Cost by group</h4>
     {#if current.groups.length}<Button type="button" size="sm" variant="ghost" onclick={() => openAll(!allOpened)}>{#if allOpened}<ChevronsDownUp data-icon="inline-start"/>Close all{:else}<ChevronsUpDown data-icon="inline-start"/>Open all{/if}</Button>{/if}
    </div>
    {#each current.groups as g, gi (g.id)}{const gt = $derived(totals.groups[gi])}
     <!-- A group not opened yet has no entry in opened. Bound to nothing, Collapsible stops with an error, and the page stayed empty. -->
     <Collapsible.Root class="border-b" bind:open={() => !!opened[g.id], v => opened[g.id] = v}>
      <Collapsible.Trigger class="flex w-full cursor-pointer items-center gap-2 px-3 py-2 text-left hover:bg-muted">
       <ChevronRight class={['size-4 shrink-0 text-muted-foreground transition-transform', opened[g.id] && 'rotate-90']}/>
       <span class="min-w-0 flex-1 truncate font-medium">{g.name || 'Group'}</span>
       <span class="label hidden sm:inline">{lines(g.lines.length)}{gt.mg ? ` · ${grams(gt.mg)}` : ''}{gt.days ? ` · ${gt.days} days` : ''}</span>
       <span class="font-semibold tabular-nums">{money(gt.paise)}</span>
      </Collapsible.Trigger>
      <Collapsible.Content>
       {#if g.lines.length}<Table.Root class="w-full text-sm"><tbody>
        {#each g.lines as l (l.id)}{const cost = $derived(marginLineCost(l))}{const credit = $derived(marginLineCost(l, true))}
         <tr class="border-t border-dashed"><td class="py-1.5 pr-2 pl-9">{l.name || 'Unnamed cost'}<div class="label">{marginQtyText(l)} × {moneyRate(l.ratePaise, l.rateMilli)} / {marginRateUnit(l)}{l.creditPaise || l.creditMilli ? ` · credit ${moneyRate(l.creditPaise, l.creditMilli)}` : ''}{l.days ? ` · ${l.days} days` : ''}</div></td>
          <td class="num py-1.5 pr-3 align-top">{money(cost)}{#if credit !== cost}<div class="label">{money(credit)} credit</div>{/if}</td></tr>
        {/each}
       </tbody></Table.Root>{:else}<p class="label pb-2 pl-9">No costs in this group.</p>{/if}
      </Collapsible.Content>
     </Collapsible.Root>
    {/each}
    <dl class="grid gap-1.5 px-3 py-2.5 text-sm">
     <div class="sum-row"><dt>Cost lines</dt><dd>{money(totals.linesPaise)}</dd></div>
     <div class="sum-row"><dt>+ Material cost</dt><dd>{money(current.materialPaise)}</dd></div>
     <div class="sum-row"><dt>+ Other cost</dt><dd>{money(current.otherPaise)}</dd></div>
     <div class="sum-row border-t pt-2 text-base font-semibold text-rose-700"><dt>= Total cost</dt><dd>{money(totals.costPaise)}</dd></div>
     {#if totals.creditCostPaise !== totals.costPaise}<div class="sum-row text-rose-700"><dt>Total cost on credit rates</dt><dd>{money(totals.creditCostPaise)}</dd></div>{/if}
     {#if totals.mg || totals.days}<div class="sum-row text-amber-900"><dt>Metal · days of work</dt><dd>{grams(totals.mg)} · {totals.days} days</dd></div>{/if}
    </dl>
   </div>
   <div class="grid min-w-0 content-start gap-3">
    <div class="grid gap-3 sm:grid-cols-2">{#each prices as p (p.title)}{@render priceCard(p)}{/each}</div>
    {#if totals.debitUplift}<p class="label">The debit price is {money(totals.debitUplift)} above the cash price (with GST). The debit price starts from the credit rates, or the cash rate where a line has none.</p>{/if}
    {#if current.piecesPerKg > 0}<p class="label">Per piece: the price divided by {current.piecesPerKg} pieces per kg. Per piece cost {money(totals.pieceCost)}.</p>{/if}
   </div>
  </section>
 {:else}
  <p class="label">No cost estimate yet.{writable ? ' Start a new version, or copy one from another product.' : ''}</p>
 {/if}
 {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
 {#if writable}<div class="flex flex-wrap items-center gap-3">
  <Button type="button" disabled={busy || !dirty} onclick={() => save()}><Check data-icon="inline-start"/>{busy ? 'Saving…' : 'Save marginer'}</Button>
  <label class="flex items-center gap-2"><Checkbox bind:checked={auto}/>Auto-save</label>
  <span class="label">{busy ? 'Saving…' : dirty ? (auto ? 'Saving in a moment…' : 'Unsaved changes') : savedAt ? `All changes saved · ${savedAt}` : 'All changes saved'}</span>
 </div>{/if}
</div>
