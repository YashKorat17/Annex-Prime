<script module lang="ts">
 export type WorkRow = { productId: string; name: string; weight?: number; returnWeight?: number; touch?: number };
</script>
<script lang="ts">
 import { tick } from 'svelte';
 import { Plus, Trash2, PackageMinus } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import Combobox from './Combobox.svelte';
 import ScanPanel from './ScanPanel.svelte';
 import { titleWords } from '$lib/validate';
 import { grams, percent, qtyLabel, stockTotal, piecesOf, type ERPRecord } from '$lib/types';
 import { holdBeside, holdHint, type Hold } from '$lib/onhold';
 import { findLabel, readLabelCode, type Scan } from '$lib/scan';
 import OnHold from './OnHold.svelte';
 // A work's product rows, on every template: each a product picked by name, code, QR code or touch ("chain 91.6"), typed or scanned
 // (camera, paired phone, a rack's line, or a whole box), or a name that is not in products, kept as typed ("Use …"), with its weight
 // and touch. With "Remove the weight from stock" ticked, saving takes each picked product's weight off its stock at that touch (the
 // API's apply_work_stock); a typed one is left alone. Only the weight typed here moves: a return weight fills the work's own and never
 // changes stock (v1.83). given is what the saved work already took, by product|touch, which counts as in stock again while it is
 // edited. A row short of stock says so; the form shows what to add under the rows (StockShortages).
 // hold: what other pending invoices and works hold of a product, shown beside it and in the list it is picked from.
 // loading: the first products are still on their way; partial: they are only some of a long list, and find brings the others that match
 // what is typed. A row whose product is not here yet shows the name it was saved with, and nothing is said of its stock.
 // read finds what the camera's code is, and bring what a paired phone names, where the products and racks in memory may not hold it.
 let { rows = $bindable(), products, records, loading = false, partial = false, search: find, read, bring, metal, imit, removeStock = $bindable(false), given = {}, hold = () => undefined, label, onfocusrow, onfocusreturn }: { rows: WorkRow[]; products: ERPRecord[]; records: ERPRecord[]; loading?: boolean; partial?: boolean; search: (q: string) => Promise<string[]>; read?: (code: string) => Promise<ReturnType<typeof findLabel>>; bring?: (s: Scan) => Promise<unknown>; metal: string; imit: boolean; removeStock?: boolean; given?: Record<string, number>; hold?: (p: ERPRecord) => Hold | undefined; label: string; onfocusrow?: (i: number) => void; onfocusreturn?: (i: number) => void } = $props();
 let el = $state<HTMLDivElement>(); let error = $state('');
 const key = (id: string, touchBps: number) => `${id}|${imit ? 0 : touchBps}`;
 const touchOf = (row: WorkRow) => imit ? 0 : Math.round((row.touch || 0) * 100);
 // One option for each product, then one for each touch it holds in stock, so a touch can be searched and picked at once.
 let options = $derived((products ?? []).flatMap(p => {
  const text = `${p.name ?? ''} ${p.code ?? ''} ${p.qrCode ?? ''} ${p.category ?? ''}`, lines = imit ? [] : (p.stocks ?? []).filter(s => s.weightMg > 0);
  const held = imit ? qtyLabel(stockTotal(p), piecesOf(p.stocks ?? [])) : lines.map(s => `${percent(s.touchBps)} ${grams(s.weightMg)}`).join(', ') || 'no stock';
  return [{ value: `${p.id}|`, label: p.name, hint: `${p.code} · ${held}${holdHint(hold(p))}`, text, exact: [p.qrCode, p.code].filter(Boolean), db: true },
   ...lines.map(s => ({ value: `${p.id}|${s.touchBps}`, label: `${p.name} · ${percent(s.touchBps)}`, hint: `${grams(s.weightMg)} in stock${holdHint(holdBeside(hold(p), '', s.touchBps))}`, text: `${text} ${s.touchBps / 100} ${percent(s.touchBps)}`, exact: [], db: true }))];
 }));
 // The vector search finds products; each brings its touch options along, or of them those that hold every word typed ("chain 91.6").
 // A label's code is searched by the product's code in it.
 const search = (q: string) => find(readLabelCode(q).base).then(ids => {
  const words = q.toLowerCase().split(/\s+/);
  return ids.flatMap(id => {
   const own = options.filter(o => o.value.startsWith(`${id}|`)), fit = own.filter(o => words.every(w => o.text.toLowerCase().includes(w)));
   return (fit.length ? fit : own).map(o => o.value);
  });
 });
 const here = (row: WorkRow) => products.some(p => p.id === row.productId);
 const picked = (row: WorkRow) => { if (!row.productId) return ''; const v = `${row.productId}|${touchOf(row)}`; return !imit && options.some(o => o.value === v) ? v : `${row.productId}|`; };
 // The touch a product goes out at when none was picked: the stock line holding the most.
 const mainTouch = (p: ERPRecord) => [...(p.stocks ?? [])].sort((a, b) => b.weightMg - a.weightMg)[0]?.touchBps ?? 0;
 // Stock against what the rows take (the weight given), by product and touch.
 const takeMgOf = (r: WorkRow) => Math.round((r.weight || 0) * 1000);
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
 // One after another, in the order they are scanned, however long bringing each takes.
 let turn = Promise.resolve();
 function onscan(s: Scan) { turn = turn.then(async () => { await bring?.(s); take(s); }).catch(e => { error = (e as Error).message; }); }
 function take(s: Scan) {
  error = '';
  if (s.productId) { put(s.productId, s.touchBps); return; }
  const box = records.find(x => x.kind === 'racks' && x.id === s.rackId);
  if (box?.box) for (const item of box.rackItems) put(item.productId, item.touchBps, item.weightMg);
 }
 // A code typed into a row's box by a barcode scanner, then Enter: a product's own, or a label's with the purity it says, puts the product
 // into that row, as the camera's scan does. One of another metal is said to be that, where the text can be a code (no space, a digit in it).
 function typedCode(row: WorkRow, i: number, text: string) {
  // Enter in a box that nothing was typed into hands over the name of the product picked in it.
  if (row.productId && (text === row.name || text.startsWith(`${row.name} · `))) return false;
  const hit = findLabel(text, products); if (hit) { pick(row, i, `${hit.record.id}|${hit.touchBps || ''}`); return true; }
  const other = /\s/.test(text) || !/\d/.test(text) ? undefined : findLabel(text, records)?.record; if (other?.kind !== 'products') return false;
  error = `${other.name} is ${other.metal}; this work is ${metal}.`;
  return true;
 }
 // A name not in products: the row keeps it, with no product, so it never moves stock.
 function typeName(row: WorkRow, i: number, text: string, fromBlur = false) { error = ''; row.productId = ''; row.name = titleWords(text); if (!fromBlur) void focus(`input[aria-label="Weight of work product ${i + 1}"]`); }
 async function add() { rows.push({ productId: '', name: '', weight: undefined, touch: undefined }); await focus(`input[aria-label="Work product ${rows.length}"]`); }
 // Enter goes on from the weight to the touch, and from the touch (or the weight, with no touch) to a new row, instead of saving.
 function next(e: KeyboardEvent, i: number, touch: boolean) { if (e.key !== 'Enter') return; e.preventDefault(); if (!touch && !imit) void focus(`input[aria-label="Purity of work product ${i + 1}"]`); else void add(); }
 // Remembered on this browser, for the next work.
 function keep() { try { localStorage.setItem('annexprime:work-remove-stock', removeStock ? '1' : '0'); } catch { /* no storage */ } }
</script>
<div class="grid gap-2" bind:this={el}>
 <div class="flex flex-wrap items-center gap-2"><ScanPanel target="doc" label={label} {records} {read} {metal} {onscan}/></div>
 {#each rows as row, i (i)}
  {const k = $derived(row.productId ? key(row.productId, touchOf(row)) : '')}{const have = $derived(row.productId ? held(row) : 0)}{const noTouch = $derived(removeStock && !imit && !!k && !touchOf(row))}{const known = $derived(here(row))}{const short = $derived(removeStock && !!k && !noTouch && (wanted[k] ?? 0) > have)}
  <div class={['grid grid-cols-2 items-end gap-2', removeStock ? 'sm:grid-cols-[minmax(0,1fr)_6.5rem_6.5rem_5.5rem_auto]' : 'sm:grid-cols-[minmax(0,1fr)_7rem_6rem_auto]']}>
   <div class="col-span-2 sm:col-span-1"><Combobox label={`Work product ${i + 1}`} placeholder={imit ? 'Name, code or QR code' : 'Name, code, QR code or purity'} {options} {search} {loading} {partial} value={picked(row)} typed={known ? undefined : row.name} onchange={v => pick(row, i, v)} free={(t, fromBlur) => typeName(row, i, t, fromBlur)} code={t => typedCode(row, i, t)}/></div>
   <Input aria-label={`Weight of work product ${i + 1}`} type="number" min="0.001" step="0.001" inputmode="decimal" placeholder="Weight g" bind:value={row.weight} onfocus={() => onfocusrow?.(i)} onkeydown={e => next(e, i, false)}/>
   {#if removeStock}<Input aria-label={`Return weight of work product ${i + 1}`} type="number" min="0" step="0.001" inputmode="decimal" placeholder="Return g" bind:value={row.returnWeight} onfocus={() => onfocusreturn?.(i)} onkeydown={e => next(e, i, false)}/>{/if}
   {#if imit}<span></span>{:else}<Input aria-label={`Purity of work product ${i + 1}`} type="number" min="0" max="100" step="0.01" inputmode="decimal" placeholder="Purity %" list={row.productId ? `work-touches-${i}` : undefined} bind:value={row.touch} onkeydown={e => next(e, i, true)}/>
    {#if row.productId}<datalist id={`work-touches-${i}`}>{#each products.find(x => x.id === row.productId)?.stocks ?? [] as s (s.touchBps)}<option value={s.touchBps / 100}>{grams(s.weightMg)}</option>{/each}</datalist>{/if}{/if}
   <Button type="button" size="icon" variant="ghost" aria-label={`Remove work product ${i + 1}`} onclick={() => rows.splice(i, 1)}><Trash2/></Button>
   {#if noTouch}<p class="label col-span-full">Enter the purity of {row.name}: stock is kept by purity, and what is missing can be added here.</p>
   {:else if known}<p class={['col-span-full text-sm tabular-nums', short ? 'text-destructive' : 'label']}>{short ? `Only ${grams(have)} of ${row.name} in stock${imit ? '' : ` at ${percent(touchOf(row))}`}: add the stock below, lower the weight or untick Remove the weight from stock.` : `${grams(have)} in stock${imit ? '' : ` at ${percent(touchOf(row))}`}${removeStock && (wanted[k] ?? 0) !== 0 ? ` · ${grams(have - wanted[k])} left after this work` : ''}`}</p>
   {const p = $derived(products.find(x => x.id === row.productId))}{#if p && hold(p)}<div class="col-span-full"><OnHold hold={hold(p)} stock={{ mg: stockTotal(p), pcs: piecesOf(p.stocks) }}/></div>{/if}
   {:else if row.name && !row.productId}<p class="label col-span-full">{row.name} is not in your products: kept on the work as typed; stock is not touched.</p>{/if}
  </div>
 {/each}
 {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
 <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
  <Button type="button" size="sm" variant="outline" onclick={add}><Plus data-icon="inline-start"/>Add product</Button>
  <label class="flex items-center gap-2"><Checkbox bind:checked={removeStock} onCheckedChange={keep}/><PackageMinus class="size-4"/>Remove the weight from stock</label>
 </div>
 <p class="label">{removeStock ? 'Saving takes only the weight you enter off each picked product’s stock at that purity. Return g is kept on the work and does not change stock. Products typed by name stay as they are; editing moves stock by the change, and deleting puts it back.' : 'Stock stays as it is. Tick Remove the weight from stock to take the picked products’ weights off stock when the work is saved. A product not in your list can be typed by name: it is kept on the work and never moves stock.'}</p>
</div>
