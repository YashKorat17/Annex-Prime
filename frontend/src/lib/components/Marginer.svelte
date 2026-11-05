<script lang="ts">
 import { onDestroy } from 'svelte';
 import { Plus, Trash2, Copy, Star, Save, Columns3, GripVertical, ChevronUp, ChevronDown } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { blankMarginer, copyMarginer, costBook, grams, marginTotals, marginUnits, money, percent, uid, type ERPRecord, type MarginLine, type MarginUnit, type Marginer } from '$lib/types';
 // The product marginer: cost estimates of one product in versions, as in Annex Enterprise's cost estimator. Each version prices its
 // cost lines (by weight, or pieces × weight) in groups, adds material and other costs, and quotes a cash and a debit price with their
 // margins, each without and with GST. One version is primary. A version can start blank, as a copy of another, or as a copy from another product.
 // Groups and lines move by dragging their handle (a line also into another group), or with the arrows on a touch screen.
 // Auto-save (on unless turned off in this browser) saves a moment after each change.
 let { product, records, store, writable }: { product: ERPRecord; records: ERPRecord[]; store: WorkspaceStore; writable: boolean } = $props();
 // The editor keeps rupees, units and percents as typed; saving turns them into paise, thousandths and hundredths of a percent.
 type EditLine = { id: string; kind: MarginLine['kind']; name: string; pieces?: number; qty?: number; unit: MarginUnit; rate?: number; credit?: number; days?: number };
 type EditGroup = { id: string; name: string; lines: EditLine[] };
 type Edit = { id: string; name: string; primary: boolean; notes: string; updatedAt: string; material?: number; other?: number; cash?: number; debit?: number; gst?: number; ppk?: number; groups: EditGroup[] };
 const n = (v: number | undefined, by: number) => Math.round((Number(v) || 0) * by);
 const toEdit = (m: Marginer): Edit => ({ id: m.id, name: m.name, primary: m.primary, notes: m.notes, updatedAt: m.updatedAt, material: m.materialPaise / 100, other: m.otherPaise / 100, cash: m.cashMarginBps / 100, debit: m.debitMarginBps / 100, gst: m.gstBps / 100, ppk: m.piecesPerKg || undefined,
  groups: m.groups.map(g => ({ id: g.id, name: g.name, lines: g.lines.map(l => ({ id: l.id, kind: l.kind, name: l.name, pieces: l.kind === 'piece' ? l.pieces / 1000 : undefined, qty: l.qty ? l.qty / 1000 : undefined, unit: l.unit, rate: l.ratePaise ? l.ratePaise / 100 : undefined, credit: l.creditPaise ? l.creditPaise / 100 : undefined, days: l.days || undefined })) })) });
 const toApi = (e: Edit): Marginer => ({ id: e.id, name: e.name.trim(), primary: e.primary, notes: e.notes, updatedAt: e.updatedAt, materialPaise: n(e.material, 100), otherPaise: n(e.other, 100), cashMarginBps: n(e.cash, 100), debitMarginBps: n(e.debit, 100), gstBps: n(e.gst, 100), piecesPerKg: n(e.ppk, 1),
  groups: e.groups.map(g => ({ id: g.id, name: g.name, lines: g.lines.map(l => ({ id: l.id, kind: l.kind, name: l.name.trim(), pieces: l.kind === 'piece' ? n(l.pieces, 1000) : 0, qty: n(l.qty, 1000), unit: l.unit, ratePaise: n(l.rate, 100), creditPaise: n(l.credit, 100), days: n(l.days, 1) })) })) });
 const savedList = () => (product.marginers ?? []).map(toEdit);
 let versions = $state<Edit[]>(savedList());
 let active = $state(versions.find(v => v.primary)?.id ?? versions[0]?.id ?? '');
 let v = $derived(versions.find(x => x.id === active));
 let apiList = $derived(versions.map(toApi));
 let totals = $derived(v ? marginTotals(toApi(v)) : null);
 // Unsaved: what the editor holds differs from the product's saved versions (their saved times aside).
 const shape = (list: Marginer[]) => JSON.stringify(list.map(m => ({ ...m, updatedAt: '' })));
 let dirty = $derived(shape(apiList) !== shape(savedList().map(toApi)));
 let busy = $state(false); let error = $state(''); let comparing = $state(false); let savedAt = $state('');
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
 function addLine(g: EditGroup, kind: MarginLine['kind']) { g.lines.push({ id: uid(), kind, name: '', unit: kind === 'piece' ? 'pieces' : 'grams', pieces: kind === 'piece' ? 1 : undefined }); }
 function fill(l: EditLine) { const hit = book.get(l.name.trim().toLowerCase())?.line; if (!hit || l.rate) return; l.kind = hit.kind; l.unit = hit.unit; l.rate = hit.ratePaise / 100; l.credit = hit.creditPaise ? hit.creditPaise / 100 : undefined; l.days = hit.days || undefined; }
 const lineAmount = (l: EditLine, credit = false) => { const q = l.kind === 'piece' ? (l.qty ? (l.pieces || 0) * l.qty : (l.pieces || 0)) : (l.qty || 0); return Math.round(q * n(credit && l.credit ? l.credit : l.rate, 100)); };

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
  catch (e) { error = (e as Error).message; } finally { busy = false; }
 }
 // Auto-save: a change saves 1.5 seconds after typing stops; one save at a time, and a change made meanwhile saves after it.
 const autoKey = 'annexprime-marginer-autosave';
 let auto = $state((() => { try { return localStorage.getItem(autoKey) !== 'off'; } catch { return true; } })());
 $effect(() => { try { localStorage.setItem(autoKey, auto ? 'on' : 'off'); } catch { /* no storage */ } });
 let timer: ReturnType<typeof setTimeout> | undefined;
 $effect(() => {
  const due = auto && writable && dirty && !busy && !drag; void apiList;
  clearTimeout(timer);
  if (due) timer = setTimeout(() => void save(true), 1500);
 });
 // Leaving the page saves what auto-save had not saved yet.
 onDestroy(() => { clearTimeout(timer); if (auto && writable && dirty && !busy && !check()) void store.saveMarginers(product, apiList).catch(() => toast.error('The last marginer changes could not be saved')); });
 const rows: [string, (t: ReturnType<typeof marginTotals>) => string][] = [['Cost lines', t => money(t.linesPaise)], ['Total cost', t => money(t.costPaise)], ['Cash price without GST', t => money(t.cashBeforeGst)], ['Cash price with GST', t => money(t.cashPrice)], ['Cash profit', t => money(t.cashProfit)], ['Debit price without GST', t => money(t.debitBeforeGst)], ['Debit price with GST', t => money(t.debitPrice)], ['Debit profit', t => money(t.debitProfit)], ['Metal weight', t => grams(t.mg)], ['Days', t => String(t.days)], ['Cash price per piece (with GST)', t => t.pieceCash ? money(t.pieceCash) : '—']];
</script>
<div class="grid gap-4">
 <div class="flex flex-wrap items-center gap-2" role="tablist" aria-label="Versions">
  {#each versions as x (x.id)}{@const t = marginTotals(toApi(x))}<Button type="button" role="tab" aria-selected={x.id === active} variant={x.id === active && !comparing ? 'default' : 'outline'} size="sm" class="h-auto py-1.5" onclick={() => { active = x.id; comparing = false; }}>{#if x.primary}<Star class="size-3.5" aria-label="Primary"/>{/if}{x.name || 'Unnamed'}<span class="font-normal opacity-75">{money(t.cashBeforeGst)} · {money(t.cashPrice)} GST</span></Button>{/each}
  {#if versions.length > 1}<Button type="button" size="sm" variant={comparing ? 'default' : 'ghost'} onclick={() => comparing = !comparing}><Columns3 data-icon="inline-start"/>Compare</Button>{/if}
  {#if writable}<Button type="button" size="sm" variant="ghost" onclick={() => add(blankMarginer(nextName()))}><Plus data-icon="inline-start"/>New version</Button>{/if}
 </div>
 {#if writable && sources.length}<div class="flex flex-wrap items-end gap-2 rounded-md bg-muted p-3"><span class="label w-full">Copy a marginer from another product</span>
  <select class="select min-w-48" aria-label="Product" bind:value={sourceId} onchange={() => sourceVersion = source?.marginers?.find(x => x.primary)?.id ?? source?.marginers?.[0]?.id ?? ''}><option value="">Choose a product</option>{#each sources as p (p.id)}<option value={p.id}>{p.name} · {p.code}</option>{/each}</select>
  {#if source}<select class="select min-w-40" aria-label="Version" bind:value={sourceVersion}>{#each source.marginers ?? [] as m (m.id)}<option value={m.id}>{m.name}{m.primary ? ' (primary)' : ''} · {money(marginTotals(m).cashPrice)}</option>{/each}</select>{/if}
  <Button type="button" size="sm" variant="outline" disabled={!sourceVersion} onclick={copyFrom}><Copy data-icon="inline-start"/>Copy here</Button></div>{/if}

 {#if comparing}
  <div class="overflow-x-auto rounded-md border px-2"><table class="data-table w-full"><thead><tr><th></th>{#each versions as x (x.id)}<th class="num">{x.primary ? '★ ' : ''}{x.name}</th>{/each}</tr></thead><tbody>
   {#each rows as [label, show] (label)}<tr><td>{label}</td>{#each versions as x (x.id)}<td class="num">{show(marginTotals(toApi(x)))}</td>{/each}</tr>{/each}
  </tbody></table></div>
 {:else if v && totals}
  <!-- Never disabled while saving: auto-save runs while you type. -->
  <fieldset class="grid gap-4" disabled={!writable}>
   <div class="flex flex-wrap items-end gap-2">
    <label class="field min-w-56 flex-1"><span class="label">Version name</span><Input maxlength={80} bind:value={v.name}/></label>
    {#if !v.primary}<Button type="button" variant="outline" onclick={makePrimary}><Star data-icon="inline-start"/>Make primary</Button>{:else}<span class="label py-2">Primary: the product's answer</span>{/if}
    <Button type="button" variant="outline" onclick={duplicate}><Copy data-icon="inline-start"/>Duplicate</Button>
    <Button type="button" variant="ghost" onclick={remove}><Trash2 data-icon="inline-start"/>Delete version</Button>
   </div>
   <datalist id="cost-book">{#each [...book.values()] as b (b.line.id)}<option value={b.line.name}>{money(b.line.ratePaise)} / {marginUnits[b.line.unit]}</option>{/each}</datalist>
   {#each v.groups as g, gi (g.id)}{@const gt = totals.groups[gi]}
    <section class={['grid gap-2 rounded-md border p-3 transition-colors', over === `g${gi}` && 'border-black bg-muted', drag?.line === undefined && drag?.group === gi && 'opacity-50']} aria-label={`Group ${g.name}`}
     ondragover={e => enter(e, `g${gi}`, !!drag && (drag.line !== undefined || drag.group !== gi))} ondragleave={() => { if (over === `g${gi}`) over = ''; }} ondrop={e => dropOnGroup(e, gi)}>
     <div class="flex flex-wrap items-center gap-2">
      {#if writable}<span class="cursor-grab text-muted-foreground active:cursor-grabbing" role="button" tabindex="-1" aria-label={`Drag group ${g.name}`} title="Drag to move the group" draggable="true" ondragstart={e => start(e, { group: gi })} ondragend={end}><GripVertical class="size-4"/></span>
      <span class="flex"><Button type="button" size="icon-sm" variant="ghost" aria-label="Move group up" disabled={gi === 0} onclick={() => moveGroup(gi, gi - 1)}><ChevronUp/></Button><Button type="button" size="icon-sm" variant="ghost" aria-label="Move group down" disabled={gi === v.groups.length - 1} onclick={() => moveGroup(gi, gi + 1)}><ChevronDown/></Button></span>{/if}
      <Input class="max-w-56 font-medium" aria-label="Group name" maxlength={80} bind:value={g.name}/><span class="label ml-auto tabular-nums">{money(gt?.paise ?? 0)}{gt?.mg ? ` · ${grams(gt.mg)}` : ''}{gt?.days ? ` · ${gt.days} days` : ''}</span><Button type="button" size="icon" variant="ghost" aria-label="Remove group" onclick={() => v!.groups.splice(gi, 1)}><Trash2/></Button>
     </div>
     {#if g.lines.length}<div class="overflow-x-auto"><table class="data-table w-full min-w-[56rem]"><thead><tr>{#if writable}<th class="w-16"></th>{/if}<th>Cost</th><th class="num">Pieces</th><th class="num">Qty</th><th>Unit</th><th class="num">Rate (₹)</th><th class="num">Credit rate (₹)</th><th class="num">Days</th><th class="num">Amount</th><th></th></tr></thead><tbody>
      {#each g.lines as l, li (l.id)}<tr class={[over === `l${gi}.${li}` && 'bg-muted shadow-[inset_0_2px_0_0_black]', drag?.group === gi && drag?.line === li && 'opacity-50']} ondragover={e => { if (drag?.line !== undefined) { e.stopPropagation(); enter(e, `l${gi}.${li}`, true); } }} ondrop={e => dropOnLine(e, gi, li)}>
       {#if writable}<td class="whitespace-nowrap"><span class="inline-flex cursor-grab align-middle text-muted-foreground active:cursor-grabbing" role="button" tabindex="-1" aria-label={`Drag ${l.name || 'cost line'}`} title="Drag to move the line, also into another group" draggable="true" ondragstart={e => start(e, { group: gi, line: li })} ondragend={end}><GripVertical class="size-4"/></span><span class="inline-flex"><Button type="button" size="icon-sm" variant="ghost" aria-label="Move line up" disabled={gi === 0 && li === 0} onclick={() => stepLine(gi, li, -1)}><ChevronUp/></Button><Button type="button" size="icon-sm" variant="ghost" aria-label="Move line down" disabled={gi === v.groups.length - 1 && li === g.lines.length - 1} onclick={() => stepLine(gi, li, 1)}><ChevronDown/></Button></span></td>{/if}
       <td><Input aria-label="Cost name" list="cost-book" maxlength={120} bind:value={l.name} onchange={() => fill(l)} placeholder={l.kind === 'piece' ? 'e.g. Stone setting' : 'e.g. Casting'}/></td>
       <td class="w-24">{#if l.kind === 'piece'}<Input aria-label="Pieces" type="number" min="0" step="1" bind:value={l.pieces}/>{:else}<span class="label">—</span>{/if}</td>
       <td class="w-28"><Input aria-label={l.kind === 'piece' ? 'Weight of one piece' : 'Quantity'} type="number" min="0" step="0.001" bind:value={l.qty} placeholder={l.kind === 'piece' ? 'per piece' : ''}/></td>
       <td class="w-28"><select class="select" aria-label="Unit" bind:value={l.unit}>{#each Object.entries(marginUnits) as [u, label] (u)}<option value={u}>{label}</option>{/each}</select></td>
       <td class="w-28"><Input aria-label="Rate" type="number" min="0" step="0.01" bind:value={l.rate}/></td>
       <td class="w-28"><Input aria-label="Credit rate" type="number" min="0" step="0.01" bind:value={l.credit} placeholder="Same"/></td>
       <td class="w-20"><Input aria-label="Days" type="number" min="0" step="1" bind:value={l.days}/></td>
       <td class="num whitespace-nowrap">{money(lineAmount(l))}{#if l.credit}<div class="label">{money(lineAmount(l, true))} credit</div>{/if}</td>
       <td><Button type="button" size="icon" variant="ghost" aria-label="Remove cost" onclick={() => g.lines.splice(li, 1)}><Trash2/></Button></td>
      </tr>{/each}
     </tbody></table></div>{:else if drag?.line !== undefined}<p class="label rounded-md border border-dashed px-3 py-2">Drop the line here</p>{/if}
     <div class="flex flex-wrap gap-2"><Button type="button" size="sm" variant="outline" onclick={() => addLine(g, 'weight')}><Plus data-icon="inline-start"/>Weight line</Button><Button type="button" size="sm" variant="outline" onclick={() => addLine(g, 'piece')}><Plus data-icon="inline-start"/>Piece line</Button></div>
    </section>
   {/each}
   <Button type="button" variant="outline" class="justify-self-start" onclick={() => v!.groups.push({ id: uid(), name: 'Other', lines: [] })}><Plus data-icon="inline-start"/>Add group</Button>
   <div class="grid gap-4 md:grid-cols-[1fr_22rem]">
    <div class="grid content-start gap-3 sm:grid-cols-3">
     <label class="field"><span class="label">Material cost (₹)</span><Input type="number" min="0" step="0.01" bind:value={v.material}/></label>
     <label class="field"><span class="label">Other cost (₹)</span><Input type="number" min="0" step="0.01" bind:value={v.other}/></label>
     <label class="field"><span class="label">Pieces per kg</span><Input type="number" min="0" step="1" bind:value={v.ppk} placeholder="For a per-piece price"/></label>
     <label class="field"><span class="label">Cash margin (%)</span><Input type="number" min="0" max="1000" step="0.01" bind:value={v.cash}/></label>
     <label class="field"><span class="label">Debit margin (%)</span><Input type="number" min="0" max="1000" step="0.01" bind:value={v.debit}/></label>
     <label class="field"><span class="label">GST (%)</span><Input type="number" min="0" max="100" step="0.01" bind:value={v.gst} placeholder="3"/></label>
     <label class="field sm:col-span-3"><span class="label">Notes</span><Textarea maxlength={2000} rows={2} bind:value={v.notes}/></label>
    </div>
    <dl class="grid content-start gap-1.5 rounded-md bg-muted p-3 text-sm">
     <div class="sum-row"><dt>Cost lines</dt><dd>{money(totals.linesPaise)}</dd></div>
     <div class="sum-row font-semibold"><dt>Total cost</dt><dd>{money(totals.costPaise)}</dd></div>
     <div class="sum-row mt-2 font-semibold"><dt>Cash price without GST (+{percent(n(v.cash, 100))})</dt><dd>{money(totals.cashBeforeGst)}</dd></div>
     <div class="sum-row"><dt>GST {percent(n(v.gst, 100))}</dt><dd>{money(totals.cashGst)}</dd></div>
     <div class="sum-row font-semibold"><dt>Cash price with GST</dt><dd>{money(totals.cashPrice)}</dd></div>
     <div class="sum-row"><dt>Cash profit</dt><dd>{money(totals.cashProfit)}</dd></div>
     <div class="sum-row mt-2"><dt>Cost on credit</dt><dd>{money(totals.creditCostPaise)}</dd></div>
     <div class="sum-row font-semibold"><dt>Debit price without GST (+{percent(n(v.debit, 100))})</dt><dd>{money(totals.debitBeforeGst)}</dd></div>
     <div class="sum-row"><dt>GST {percent(n(v.gst, 100))}</dt><dd>{money(totals.debitGst)}</dd></div>
     <div class="sum-row font-semibold"><dt>Debit price with GST</dt><dd>{money(totals.debitPrice)}</dd></div>
     <div class="sum-row"><dt>Debit profit</dt><dd>{money(totals.debitProfit)}</dd></div>
     {#if totals.mg || totals.days}<div class="sum-row mt-2"><dt>Metal · days</dt><dd>{grams(totals.mg)} · {totals.days}</dd></div>{/if}
     {#if totals.pieceCash}<div class="sum-row"><dt>Per piece: cost</dt><dd>{money(totals.pieceCost)}</dd></div>
      <div class="sum-row"><dt>Per piece: cash without · with GST</dt><dd>{money(totals.pieceCashBeforeGst)} · {money(totals.pieceCash)}</dd></div>
      <div class="sum-row"><dt>Per piece: debit without · with GST</dt><dd>{money(totals.pieceDebitBeforeGst)} · {money(totals.pieceDebit)}</dd></div>{/if}
    </dl>
   </div>
  </fieldset>
 {:else}
  <p class="label">No cost estimate yet.{writable ? ' Start a new version, or copy one from another product.' : ''}</p>
 {/if}
 {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
 {#if writable}<div class="flex flex-wrap items-center gap-3">
  <Button type="button" disabled={busy || !dirty} onclick={() => save()}><Save data-icon="inline-start"/>{busy ? 'Saving…' : 'Save marginer'}</Button>
  <label class="flex items-center gap-2"><input type="checkbox" bind:checked={auto}/>Auto-save</label>
  <span class="label">{busy ? 'Saving…' : dirty ? (auto ? 'Saving in a moment…' : 'Unsaved changes') : savedAt ? `All changes saved · ${savedAt}` : 'All changes saved'}</span>
 </div>{/if}
</div>
