<script module lang="ts">
 import { uid, type WeightUnit } from '$lib/types';
 /** One piece as it is typed: its name, its weight in the metal's own unit (g or kg) and its purity in percent. A box that was
  * emptied is null: no purity is not a purity of 0, which is alloy. */
 export interface EstimatePiece { id: string; name: string; weight?: number | null; purity?: number | null }
 /** The estimate on the page. id is blank until it is created; saved is what the server holds of it, to tell what was changed since. */
 export interface EstimateDraft { id: string; name: string; productId: string; productName: string; productCode: string; pieces: EstimatePiece[]; saved: string }
 /** An estimate as the server keeps it (backend meltestimates.rs). */
 export interface MeltEstimate {
  id: string; metal: string; name: string; productId?: string; productName?: string; productCode?: string;
  pieces: { name: string; weightMg: number; touchBps: number }[]; weightMg: number; fineMg: number; touchBps: number; createdAt: string;
 }
 const blankPiece = (): EstimatePiece => ({ id: uid(), name: '' });
 const perUnit = (unit: WeightUnit) => unit === 'kg' ? 1_000_000 : 1_000;
 export const blankEstimate = (): EstimateDraft => ({ id: '', name: '', productId: '', productName: '', productCode: '', pieces: [blankPiece(), blankPiece()], saved: '' });
 // What of an estimate is kept, as one text: two are the same when nothing was changed between them.
 const kept = (d: EstimateDraft, unit: WeightUnit) => JSON.stringify([d.name.trim(), d.productId, d.pieces.filter(p => p.name.trim() || p.weight != null || p.purity != null).map(p => [p.name.trim(), Math.round((p.weight ?? 0) * perUnit(unit)), p.purity == null ? null : Math.round(p.purity * 100)])]);
 export function draftOf(e: MeltEstimate, unit: WeightUnit): EstimateDraft {
  const d: EstimateDraft = { id: e.id, name: e.name, productId: e.productId ?? '', productName: e.productName ?? '', productCode: e.productCode ?? '', pieces: e.pieces.map(p => ({ id: uid(), name: p.name, weight: p.weightMg / perUnit(unit), purity: p.touchBps / 100 })), saved: '' };
  return { ...d, saved: kept(d, unit) };
 }
</script>
<script lang="ts">
 import { tick, untrack } from 'svelte';
 import { ArrowLeft, Check, Plus, Search, Trash2, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { api, listPage, type Reply } from '$lib/api';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import { fit } from '$lib/fit';
 import { canRead, dateLabel, grams, percent, type ERPRecord } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import Combobox from '../general/Combobox.svelte';
 // What purity will these pieces melt to? Each is typed with its name, weight and purity, and the answer changes with every key: the
 // fine of all of them over the weight of all of them, worked out as a melting batch works out its mix. The answer can be kept under a
 // name, and linked to the product it is for, whose page then shows it. An estimate takes nothing from stock and makes no batch.
 // draft is the page's, so what is typed stays while its other parts are open.
 let { store, draft = $bindable(), unit, writable, back }: { store: WorkspaceStore; draft: EstimateDraft; unit: WeightUnit; writable: boolean; back: () => void } = $props();

 // As many as the server keeps in one estimate.
 const most = 100;
 let mult = $derived(perUnit(unit));
 const mgOf = (p: EstimatePiece) => Math.round((p.weight ?? 0) * mult);
 const bpsOf = (p: EstimatePiece) => Math.round((p.purity ?? 0) * 100);
 const wrongPurity = (p: EstimatePiece) => p.purity != null && (p.purity < 0 || p.purity > 100);
 // Only a piece with both its weight and its purity is in the answer: one taken as 0% for want of a purity would pull it down.
 const counts = (p: EstimatePiece) => mgOf(p) > 0 && p.purity != null && !wrongPurity(p);
 const fineOf = (p: EstimatePiece) => counts(p) ? Math.round(mgOf(p) * bpsOf(p) / 10000) : 0;

 let counted = $derived(draft.pieces.filter(counts));
 let weightMg = $derived(counted.reduce((t, p) => t + mgOf(p), 0));
 let fineMg = $derived(counted.reduce((t, p) => t + fineOf(p), 0));
 let touchBps = $derived(weightMg ? Math.round(fineMg * 10000 / weightMg) : 0);
 let leftOut = $derived(draft.pieces.filter(p => !counts(p) && (p.name.trim() || p.weight != null || p.purity != null)).length);
 let changed = $derived(kept(draft, unit) !== (draft.saved || kept(blankEstimate(), unit)));

 let form = $state<HTMLFormElement>();
 // Enter in any box adds the next piece too, ready to be named.
 async function add(e: SubmitEvent) {
  e.preventDefault();
  if (draft.pieces.length >= most) return;
  draft.pieces.push(blankPiece());
  await tick();
  form?.querySelector<HTMLInputElement>('[data-piece]:last-child input')?.focus();
 }
 const cols = '@xl:grid-cols-[minmax(6rem,1fr)_8.5rem_6.5rem_7rem_2.25rem]';

 // The saved ones, 15 at a time, the last made first. Only the newest answer counts.
 let list = $state.raw<MeltEstimate[]>([]);
 let next = $state('');
 let total = $state(0);
 let q = $state('');
 let loading = $state(true);
 let failed = $state('');
 let asked = 0;
 async function load(after = '') {
  const n = ++asked;
  loading = true;
  try {
   const r = await api<Reply<MeltEstimate[]> & { next?: string; total?: number }>(`/melting/estimates?${new URLSearchParams({ metal: store.metal, q: q.trim(), after })}`);
   if (n !== asked) return;
   list = after ? [...list, ...r.data] : r.data;
   next = r.next ?? ''; total = r.total ?? total; failed = '';
  } catch (e) {
   if (n === asked) failed = (e as Error).message;
  } finally {
   if (n === asked) loading = false;
  }
 }
 // Read as the page opens, for another metal, and when somebody else saves one.
 $effect(() => { void store.metal; void store.changes.melting; untrack(() => void load()); });
 let typing: ReturnType<typeof setTimeout> | undefined;
 const find = () => { clearTimeout(typing); typing = setTimeout(() => void load(), 250); };
 $effect(() => () => clearTimeout(typing));

 // The product: its picker asks the server for what is typed, and before that shows the newest, so no list of products is loaded.
 let mayProducts = $derived(canRead(store.user?.role ?? '', 'products'));
 let products = $state.raw<ERPRecord[]>([]);
 async function findProducts(text: string) {
  const { rows } = await listPage('products', { metal: store.metal, q: text, page: '1', limit: '50' });
  const had = new Set(rows.map(p => p.id));
  products = [...rows, ...products.filter(p => !had.has(p.id))].slice(0, 300);
  return rows.map(p => p.id);
 }
 $effect(() => { void store.metal; if (mayProducts && writable) untrack(() => { products = []; void findProducts('').catch(() => { /* typing asks again */ }); }); });
 let options = $derived.by(() => {
  const out = products.map(p => ({ value: p.id, label: p.name, hint: [p.code, p.purity].filter(Boolean).join(' · '), text: `${p.name} ${p.code} ${p.qrCode} ${p.category} ${p.purity}`, exact: [p.qrCode, p.code].filter(Boolean) }));
  // The one it is linked to is not always among them, and has no name any more once it was deleted.
  if (draft.productId && !products.some(p => p.id === draft.productId)) out.unshift({ value: draft.productId, label: draft.productName || 'Deleted product', hint: draft.productCode, text: `${draft.productName} ${draft.productCode}`, exact: [draft.productCode].filter(Boolean) });
  return out;
 });
 const picked = (id: string) => { const p = products.find(x => x.id === id); if (p) { draft.productName = p.name; draft.productCode = p.code; } };

 let busy = $state(false);
 let problem = $derived(!counted.length ? 'Add a piece with its weight and purity.' : leftOut ? '' : !draft.name.trim() ? 'Enter a name to keep this estimate.' : '');
 async function save() {
  if (busy || problem || leftOut) return;
  busy = true;
  try {
   const body = { metal: store.metal, name: draft.name.trim(), productId: draft.productId, pieces: counted.map(p => ({ name: p.name.trim(), weightMg: mgOf(p), touchBps: bpsOf(p) })) };
   const r = await api<Reply<MeltEstimate>>(`/melting/estimates${draft.id ? `/${draft.id}` : ''}`, draft.id ? 'PATCH' : 'POST', body);
   draft = draftOf(r.data, unit);
   toast.success(r.message);
   await load();
  } catch (e) {
   toast.error((e as Error).message);
  } finally {
   busy = false;
  }
 }

 // Another estimate takes the place of the one on the page. What was typed and not saved is asked about first.
 let leaving = $state.raw<EstimateDraft | null>(null);
 function show(d: EstimateDraft) { leaving = null; draft = d; scrollTo({ top: 0, behavior: 'smooth' }); }
 const turnTo = (d: EstimateDraft) => { if (changed) leaving = d; else show(d); };

 let deleting = $state.raw<{ id: string; name: string } | null>(null);
 async function remove() {
  const t = deleting;
  if (!t) return;
  deleting = null; busy = true;
  try {
   toast.success((await api<Reply>(`/melting/estimates/${t.id}`, 'DELETE')).message);
   if (draft.id === t.id) draft = blankEstimate();
   await load();
  } catch (e) {
   toast.error((e as Error).message);
  } finally {
   busy = false;
  }
 }
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-center gap-2">
  <Button variant="ghost" size="sm" onclick={back}><ArrowLeft data-icon="inline-start"/>Batches</Button>
  <div class="flex min-w-0 flex-1 flex-wrap items-center gap-2">
   <h2 class="min-w-0 truncate text-lg font-semibold">Purity estimator</h2>
   {#if draft.id && changed}<span class="rounded-full bg-amber-50 px-2 py-0.5 text-xs font-medium text-amber-700">Unsaved changes</span>{/if}
  </div>
  {#if draft.id || changed}<Button variant="outline" size="sm" onclick={() => turnTo(blankEstimate())}><Plus data-icon="inline-start"/>New estimate</Button>{/if}
 </div>
 <p class="label text-sm">Add each piece with its name, weight and purity to see the purity they will melt to.</p>

 <div class="grid items-start gap-4 lg:grid-cols-[minmax(0,1fr)_20rem]">
  <!-- The browser's own checks are off: they would keep Enter from adding a piece, and what is wrong is said below. -->
  <form bind:this={form} class="@container grid gap-3 rounded-xl border bg-white p-4" novalidate autocomplete="off" onsubmit={add}>
   <div class="overflow-hidden rounded-lg border">
    <div class={['hidden gap-2 border-b bg-zinc-50 px-3 py-2 text-xs font-medium @xl:grid', cols]}>
     <span>Name</span><span class="text-right">{unit === 'kg' ? 'Weight (kg)' : 'Weight (g)'}</span><span class="text-right">Purity %</span><span class="text-right">Fine</span><span></span>
    </div>
    <div class="divide-y">
     {#each draft.pieces as p (p.id)}
      <div data-piece class={['grid grid-cols-2 gap-x-2 gap-y-2.5 p-3', cols]}>
       <label class="col-span-2 grid content-start gap-1 text-xs font-medium @xl:col-span-1"><span class="@xl:sr-only">Name</span>
        <Input maxlength={100} placeholder="Ring, chain, bar…" bind:value={p.name}/>
       </label>
       <label class="grid content-start gap-1 text-xs font-medium"><span class="@xl:sr-only">{unit === 'kg' ? 'Weight (kg)' : 'Weight (g)'}</span>
        <Input class="text-right font-medium tabular-nums" type="number" step="any" min="0" inputmode="decimal" placeholder="0" aria-invalid={(p.weight ?? 0) < 0 || undefined} bind:value={p.weight}/>
       </label>
       <label class="grid content-start gap-1 text-xs font-medium"><span class="@xl:sr-only">Purity %</span>
        <Input class="text-right font-medium tabular-nums" type="number" step="0.01" min="0" max="100" inputmode="decimal" placeholder="0–100" aria-invalid={wrongPurity(p) || undefined} bind:value={p.purity}/>
       </label>
       <div class="flex items-center gap-1.5 text-sm font-medium tabular-nums @xl:h-9 @xl:justify-end"><span class="text-muted-foreground text-xs font-normal @xl:sr-only">Fine</span><span>{counts(p) ? grams(fineOf(p)) : '—'}</span></div>
       <Button class="justify-self-end" variant="ghost" size="icon" onclick={() => draft.pieces = draft.pieces.filter(x => x.id !== p.id)} aria-label="Remove piece"><Trash2/></Button>
      </div>
     {/each}
     {#if !draft.pieces.length}<p class="label p-6 text-center text-sm">No pieces yet. Add the first one below.</p>{/if}
    </div>
   </div>
   <div class="flex flex-wrap items-center gap-2">
    <Button type="submit" size="sm" variant="outline" disabled={draft.pieces.length >= most}><Plus data-icon="inline-start"/>Add piece</Button>
    {#if draft.pieces.length}<Button size="sm" variant="ghost" onclick={() => draft.pieces = [blankPiece()]}>Clear all</Button>{/if}
   </div>
  </form>

  <section class="grid gap-3 rounded-xl border bg-white p-4" aria-label="Predicted final purity">
   <div class="min-w-0" aria-live="polite">
    <div class="label text-xs">Predicted final purity</div>
    <div class="mt-0.5 text-3xl font-semibold tabular-nums" {@attach fit}>{weightMg ? percent(touchBps) : '—'}</div>
   </div>
   <div class="grid gap-1 border-t pt-3 text-sm tabular-nums">
    <div class="flex justify-between gap-3"><span class="text-muted-foreground">Pieces</span><span class="font-medium">{counted.length}</span></div>
    <div class="flex justify-between gap-3"><span class="text-muted-foreground">Total weight</span><span class="font-medium">{grams(weightMg)}</span></div>
    <div class="flex justify-between gap-3"><span class="text-muted-foreground">Fine</span><span class="font-medium">{grams(fineMg)}</span></div>
   </div>
   {#if leftOut}<p class="rounded border border-amber-200 bg-amber-50 px-2.5 py-1.5 text-xs text-amber-800">{leftOut === 1 ? '1 piece is left out: it needs a weight and a purity of 0–100%.' : `${leftOut} pieces are left out: each needs a weight and a purity of 0–100%.`}</p>{/if}
   {#if writable}
    <form class="grid gap-3 border-t pt-3" autocomplete="off" onsubmit={e => { e.preventDefault(); void save(); }}>
     <label class="field"><span class="label">Name of the estimate</span><Input maxlength={120} placeholder="e.g. Old chains, 22K" bind:value={draft.name}/></label>
     {#if mayProducts}
      <div class="field"><span class="label">Product (optional)</span>
       <div class="flex items-center gap-1.5">
        <div class="min-w-0 flex-1"><Combobox label="Product" placeholder="Name or code" {options} search={findProducts} partial bind:value={draft.productId} onchange={picked}/></div>
        {#if draft.productId}<Button variant="ghost" size="icon" onclick={() => { draft.productId = ''; draft.productName = ''; draft.productCode = ''; }} aria-label="Take the product off"><X/></Button>{/if}
       </div>
      </div>
     {/if}
     <Button type="submit" disabled={busy || !!problem || leftOut > 0 || (!!draft.id && !changed)}><Check data-icon="inline-start"/>{busy ? 'Saving…' : !draft.id ? 'Create estimate' : changed ? 'Save changes' : 'Saved'}</Button>
     {#if problem && changed}<p class="label text-xs">{problem}</p>{/if}
    </form>
   {/if}
   {#if draft.productId && draft.productName}<a class="text-sm font-medium hover:underline" href={`/products/${draft.productId}`}>Open the product</a>{/if}
   {#if draft.id && writable}<Button variant="outline" size="sm" class="text-red-700 hover:text-red-700" disabled={busy} onclick={() => deleting = { id: draft.id, name: draft.name }}><Trash2 data-icon="inline-start"/>Delete</Button>{/if}
  </section>
 </div>

 <section class="grid gap-3 rounded-xl border bg-white p-4" aria-label="Saved estimates">
  <div class="flex flex-wrap items-center gap-x-3 gap-y-2">
   <h3 class="flex items-center gap-2 font-semibold">Saved estimates{#if total}<span class="bg-muted rounded-full px-1.5 text-xs font-medium tabular-nums">{total}</span>{/if}</h3>
   {#if next || q}
    <div class="relative ml-auto w-full sm:w-64"><Search class="text-muted-foreground pointer-events-none absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" placeholder="Search name or piece…" aria-label="Search saved estimates" bind:value={q} oninput={find}/></div>
   {/if}
  </div>
  {#if failed}<p class="rounded-lg border border-red-200 bg-red-50 px-3 py-2 text-sm text-red-700">{failed}</p>{/if}
  {#if list.length}
   <div class="divide-y rounded-lg border">
    {#each list as x (x.id)}
     <button type="button" class={['hover:bg-muted/50 grid w-full grid-cols-[minmax(0,1fr)_auto] items-center gap-3 px-3 py-2.5 text-left', draft.id === x.id && 'bg-muted/50']} onclick={() => { if (draft.id !== x.id) turnTo(draftOf(x, unit)); }}>
      <span class="min-w-0"><span class="block truncate text-sm font-medium" translate="no">{x.name}</span>
       <span class="label block truncate text-xs">{dateLabel(x.createdAt)} · {x.pieces.length === 1 ? '1 piece' : `${x.pieces.length} pieces`} · {grams(x.weightMg)}{#if x.productName}{' · '}<span translate="no">{x.productName}</span>{/if}</span></span>
      <span class="text-right text-base font-semibold tabular-nums">{percent(x.touchBps)}</span>
     </button>
    {/each}
   </div>
   {#if next}<Button variant="outline" size="sm" class="justify-self-center" disabled={loading} onclick={() => void load(next)}>Show more</Button>{/if}
  {:else if !loading && !failed}<p class="label py-6 text-center text-sm">{q.trim() ? 'No estimate matches.' : 'No saved estimates yet. Give the one above a name to keep it.'}</p>{/if}
 </section>
</div>

<Dialog.Root bind:open={() => !!leaving, v => { if (!v) leaving = null; }}>
 <Dialog.Content class="max-w-sm">
  <Dialog.Header><Dialog.Title>Leave this estimate?</Dialog.Title><Dialog.Description>What you typed is not saved and will be lost.</Dialog.Description></Dialog.Header>
  <Dialog.Footer><Button variant="outline" onclick={() => leaving = null}>Stay here</Button><Button variant="destructive" onclick={() => { if (leaving) show(leaving); }}>Leave it</Button></Dialog.Footer>
 </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={() => !!deleting, v => { if (!v) deleting = null; }}>
 <Dialog.Content class="max-w-sm">
  <Dialog.Header><Dialog.Title>Delete this estimate?</Dialog.Title><Dialog.Description><b translate="no">{deleting?.name}</b></Dialog.Description></Dialog.Header>
  <Dialog.Footer><Button variant="outline" onclick={() => deleting = null}>Cancel</Button><Button variant="destructive" onclick={remove}>Delete</Button></Dialog.Footer>
 </Dialog.Content>
</Dialog.Root>
