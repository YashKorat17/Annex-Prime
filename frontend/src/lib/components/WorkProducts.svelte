<script module lang="ts">
 export type WorkRow = { productId: string; name: string; weight?: number; returnWeight?: number; touch?: number; reason?: string };
</script>
<script lang="ts">
 import { tick } from 'svelte';
 import { Plus, Trash2, PackageMinus } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import Combobox from './Combobox.svelte';
 import ScanPanel from './ScanPanel.svelte';
 import { searchRecords } from '$lib/api';
 import { titleWords } from '$lib/validate';
 import { grams, percent, qtyLabel, stockTotal, piecesOf, type ERPRecord } from '$lib/types';
 import type { Scan } from '$lib/scan';
 // A work's product rows, on every template: each a product picked by name, code, QR code or touch ("chain 91.6"), typed or scanned
 // (camera, paired phone, a rack's line, or a whole box), or a name that is not in products, kept as typed ("Use …"), with its weight
 // and touch. With "Remove the weight from stock" ticked, saving takes each picked product's weight off its stock at that touch (the
 // API's workStock); a typed one is left alone. given is what the saved work already took, by product|touch, which counts as in stock
 // again while it is edited.
 let { rows = $bindable(), products, records, metal, imit, removeStock = $bindable(false), given = {}, label, onfocusrow, onfocusreturn }: { rows: WorkRow[]; products: ERPRecord[]; records: ERPRecord[]; metal: string; imit: boolean; removeStock?: boolean; given?: Record<string, number>; label: string; onfocusrow?: (i: number) => void; onfocusreturn?: (i: number) => void } = $props();
 let el = $state<HTMLDivElement>(); let error = $state('');
 const key = (id: string, touchBps: number) => `${id}|${imit ? 0 : touchBps}`;
 const touchOf = (row: WorkRow) => imit ? 0 : Math.round((row.touch || 0) * 100);
 // One option for each product, then one for each touch it holds in stock, so a touch can be searched and picked at once.
 let options = $derived((products ?? []).flatMap(p => {
  const text = `${p.name ?? ''} ${p.code ?? ''} ${p.qrCode ?? ''} ${p.category ?? ''}`, lines = imit ? [] : (p.stocks ?? []).filter(s => s.weightMg > 0);
  const held = imit ? qtyLabel(stockTotal(p), piecesOf(p.stocks ?? [])) : lines.map(s => `${percent(s.touchBps)} ${grams(s.weightMg)}`).join(', ') || 'no stock';
  return [{ value: `${p.id}|`, label: p.name, hint: `${p.code} · ${held}`, text, exact: [p.qrCode, p.code].filter(Boolean) },
   ...lines.map(s => ({ value: `${p.id}|${s.touchBps}`, label: `${p.name} · ${percent(s.touchBps)}`, hint: `${grams(s.weightMg)} in stock`, text: `${text} ${s.touchBps / 100} ${percent(s.touchBps)}`, exact: [] }))];
 }));
 // The vector search finds products; each brings its touch options along.
 const search = (q: string) => searchRecords(q, 'products').then(found => (found ?? []).flatMap(x => options.filter(o => o.value.startsWith(`${x.id}|`)).map(o => o.value)));
 const picked = (row: WorkRow) => { if (!row.productId) return ''; const v = `${row.productId}|${touchOf(row)}`; return !imit && options.some(o => o.value === v) ? v : `${row.productId}|`; };
 // The touch a product goes out at when none was picked: the stock line holding the most.
 const mainTouch = (p: ERPRecord) => [...(p.stocks ?? [])].sort((a, b) => b.weightMg - a.weightMg)[0]?.touchBps ?? 0;
 // Stock against what the rows take (given weight, or given minus return weight when returned), by product and touch.
 const hasReturnOf = (r: WorkRow) => removeStock && r.returnWeight !== undefined && r.returnWeight !== null && !Number.isNaN(r.returnWeight);
 const takeMgOf = (r: WorkRow) => { const wt = Math.round((r.weight || 0) * 1000); return hasReturnOf(r) ? wt - Math.round((r.returnWeight || 0) * 1000) : wt; };
 let wanted = $derived(rows.reduce<Record<string, number>>((m, r) => { if (r.productId) { const k = key(r.productId, touchOf(r)); m[k] = (m[k] ?? 0) + takeMgOf(r); } return m; }, {}));
 function held(row: WorkRow) { const p = (products ?? []).find(x => x.id === row.productId), t = touchOf(row); return ((p?.stocks ?? []).find(s => s.touchBps === t)?.weightMg ?? 0) + (given[key(row.productId, t)] ?? 0); }
 const focus = async (selector: string) => { await tick(); const box = el?.querySelector<HTMLInputElement>(selector); box?.focus(); box?.select(); };
 function pick(row: WorkRow, i: number, value: string) {
  const [id, t] = value.split('|'), p = products.find(x => x.id === id); if (!p) return;
  error = ''; const same = row.productId === p.id; row.productId = p.id; row.name = p.name;
  // A touch picked with the product wins; else one typed for this product stays; else its main stock line.
  if (!imit) row.touch = t ? Number(t) / 100 : same && row.touch ? row.touch : mainTouch(p) / 100 || undefined;
  void focus(`input[aria-label="Weight of work product ${i + 1}"]`);
 }
 // A scanned product fills the first empty row (else a new one); a box brings every line it holds, with its weight.
 function put(id: string, touchBps = 0, weightMg = 0) {
  const p = products.find(x => x.id === id);
  if (!p) { const other = records.find(x => x.id === id); error = other ? `${other.name} is ${other.metal}; this work is ${metal}.` : 'The scanned product is not available.'; return; }
  let i = rows.findIndex(r => !r.productId && !r.name.trim() && !r.weight);
  if (i < 0) { rows.push({ productId: '', name: '', weight: undefined, touch: undefined }); i = rows.length - 1; }
  const row = rows[i]; row.productId = p.id; row.name = p.name;
  if (!imit) row.touch = (touchBps || mainTouch(p)) / 100 || undefined;
  if (weightMg) row.weight = weightMg / 1000;
  void focus(`input[aria-label="Weight of work product ${i + 1}"]`);
 }
 function onscan(s: Scan) {
  error = '';
  if (s.productId) { put(s.productId, s.touchBps); return; }
  const box = records.find(x => x.kind === 'racks' && x.id === s.rackId);
  if (box?.box) for (const item of box.rackItems) put(item.productId, item.touchBps, item.weightMg);
 }
 // A name not in products: the row keeps it, with no product, so it never moves stock.
 function typeName(row: WorkRow, i: number, text: string) { error = ''; row.productId = ''; row.name = titleWords(text); void focus(`input[aria-label="Weight of work product ${i + 1}"]`); }
 async function add() { rows.push({ productId: '', name: '', weight: undefined, touch: undefined }); await focus(`input[aria-label="Work product ${rows.length}"]`); }
 // Enter goes on from the weight to the touch, and from the touch (or the weight, with no touch) to a new row, instead of saving.
 function next(e: KeyboardEvent, i: number, touch: boolean) { if (e.key !== 'Enter') return; e.preventDefault(); if (!touch && !imit) void focus(`input[aria-label="Touch of work product ${i + 1}"]`); else void add(); }
 // Remembered on this browser, for the next work.
 function keep() { try { localStorage.setItem('annexprime:work-remove-stock', removeStock ? '1' : '0'); } catch { /* no storage */ } }
</script>
<div class="grid gap-2" bind:this={el}>
 <div class="flex flex-wrap items-center gap-2"><ScanPanel target="doc" label={label} {records} {metal} {onscan}/></div>
 {#each rows as row, i (i)}
  {@const k = row.productId ? key(row.productId, touchOf(row)) : ''}{@const have = row.productId ? held(row) : 0}{@const short = removeStock && !!k && (wanted[k] ?? 0) > have}{@const hasRet = hasReturnOf(row)}{@const rowDiff = takeMgOf(row)}
  <div class={['grid grid-cols-2 items-end gap-2', removeStock ? 'sm:grid-cols-[minmax(0,1fr)_6.5rem_6.5rem_5.5rem_auto]' : 'sm:grid-cols-[minmax(0,1fr)_7rem_6rem_auto]']}>
   <div class="col-span-2 sm:col-span-1"><Combobox label={`Work product ${i + 1}`} placeholder={imit ? 'Name, code or QR code' : 'Name, code, QR code or touch'} {options} {search} value={picked(row)} typed={row.productId ? undefined : row.name} onchange={v => pick(row, i, v)} free={t => typeName(row, i, t)}/></div>
   <Input aria-label={`Weight of work product ${i + 1}`} type="number" min="0.001" step="0.001" inputmode="decimal" placeholder="Weight g" bind:value={row.weight} onfocus={() => onfocusrow?.(i)} onkeydown={e => next(e, i, false)}/>
   {#if removeStock}<Input aria-label={`Return weight of work product ${i + 1}`} type="number" min="0" step="0.001" inputmode="decimal" placeholder="Return g" bind:value={row.returnWeight} onfocus={() => onfocusreturn?.(i)} onkeydown={e => next(e, i, false)}/>{/if}
   {#if imit}<span></span>{:else}<Input aria-label={`Touch of work product ${i + 1}`} type="number" min="0" max="100" step="0.01" inputmode="decimal" placeholder="Touch %" list={row.productId ? `work-touches-${i}` : undefined} bind:value={row.touch} onkeydown={e => next(e, i, true)}/>
    {#if row.productId}<datalist id={`work-touches-${i}`}>{#each products.find(x => x.id === row.productId)?.stocks ?? [] as s (s.touchBps)}<option value={s.touchBps / 100}>{grams(s.weightMg)}</option>{/each}</datalist>{/if}{/if}
   <Button type="button" size="icon" variant="ghost" aria-label={`Remove work product ${i + 1}`} onclick={() => rows.splice(i, 1)}><Trash2/></Button>
   {#if removeStock && row.productId && hasRet && rowDiff !== 0}<div class="col-span-full grid gap-1 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center"><Input aria-label={`Stock difference reason for ${row.name}`} maxlength={200} placeholder={rowDiff > 0 ? `Reason for removing ${grams(rowDiff)} difference (e.g. wastage, filing loss)` : `Reason for adding ${grams(-rowDiff)} difference`} bind:value={row.reason}/><span class="label text-xs tabular-nums">New return weight: {grams(Math.round((row.returnWeight || 0) * 1000))} · Diff {rowDiff > 0 ? `−${grams(rowDiff)}` : `+${grams(-rowDiff)}`}</span></div>{/if}
   {#if row.productId}<p class={['col-span-full text-sm tabular-nums', short ? 'text-destructive' : 'label']}>{short ? `Only ${grams(have)} of ${row.name} in stock${imit ? '' : ` at ${percent(touchOf(row))}`}: lower the weight or untick Remove the weight from stock.` : `${grams(have)} in stock${imit ? '' : ` at ${percent(touchOf(row))}`}${removeStock && (wanted[k] ?? 0) !== 0 ? ` · ${grams(have - wanted[k])} left after this work` : hasRet && rowDiff === 0 ? ' · full weight returned (0 removed)' : ''}`}</p>
   {:else if row.name}<p class="label col-span-full">{row.name} is not in your products: kept on the work as typed; stock is not touched.</p>{/if}
  </div>
 {/each}
 {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
 <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
  <Button type="button" size="sm" variant="outline" onclick={add}><Plus data-icon="inline-start"/>Add product</Button>
  <label class="flex items-center gap-2"><Checkbox bind:checked={removeStock} onCheckedChange={keep}/><PackageMinus class="size-4"/>Remove the weight from stock</label>
 </div>
 <p class="label">{removeStock ? 'Saving takes each picked product’s weight off its stock at that touch, or—when a product-wise Return g is entered—keeps that return weight and adjusts stock only by the difference (with reason). Products typed by name stay as they are; editing moves stock by the change, and deleting puts it back.' : 'Stock stays as it is. Tick Remove the weight from stock to take the picked products’ weights (or given minus return difference) off stock when saved. A product not in your list can be typed by name.'}</p>
</div>
