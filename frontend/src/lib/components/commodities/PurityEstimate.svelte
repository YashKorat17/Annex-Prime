<script module lang="ts">
 import { uid } from '$lib/types';
 /** One piece as it is typed: its name, its weight in the metal's own unit (g or kg) and its purity in percent. A box that was
  * emptied is null: no purity is not a purity of 0, which is alloy. */
 export interface EstimatePiece { id: string; name: string; weight?: number | null; purity?: number | null }
 /** A piece as a melting batch takes it. */
 export interface EstimatedInput { label: string; weightMg: number; touchBps: number }
 export const blankPiece = (): EstimatePiece => ({ id: uid(), name: '' });
</script>
<script lang="ts">
 import { tick } from 'svelte';
 import { ArrowLeft, Flame, Plus, Trash2 } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { fit } from '$lib/fit';
 import { grams, percent, type WeightUnit } from '$lib/types';
 // What purity will these pieces melt to? Each is typed with its name, weight and purity, and the answer changes with every key: the
 // fine of all of them over the weight of all of them, worked out as a melting batch works out its mix, so a batch made from the
 // pieces shows the same purity. Nothing is stored here; create hands the pieces to a new batch.
 let { pieces = $bindable(), unit, back, create }: { pieces: EstimatePiece[]; unit: WeightUnit; back: () => void; create?: (rows: EstimatedInput[]) => void } = $props();

 // As many as a melting batch has room for.
 const most = 100;
 const mgOf = (p: EstimatePiece) => Math.round((p.weight ?? 0) * (unit === 'kg' ? 1_000_000 : 1_000));
 const bpsOf = (p: EstimatePiece) => Math.round((p.purity ?? 0) * 100);
 const wrongPurity = (p: EstimatePiece) => p.purity != null && (p.purity < 0 || p.purity > 100);
 // Only a piece with both its weight and its purity is in the answer: one taken as 0% for want of a purity would pull it down.
 const counts = (p: EstimatePiece) => mgOf(p) > 0 && p.purity != null && !wrongPurity(p);
 const fineOf = (p: EstimatePiece) => counts(p) ? Math.round(mgOf(p) * bpsOf(p) / 10000) : 0;

 let counted = $derived(pieces.filter(counts));
 let weightMg = $derived(counted.reduce((t, p) => t + mgOf(p), 0));
 let fineMg = $derived(counted.reduce((t, p) => t + fineOf(p), 0));
 let touchBps = $derived(weightMg ? Math.round(fineMg * 10000 / weightMg) : 0);
 let leftOut = $derived(pieces.filter(p => !counts(p) && (p.name.trim() || p.weight != null || p.purity != null)).length);

 let form = $state<HTMLFormElement>();
 // Enter in any box adds the next piece too, ready to be named.
 async function add(e: SubmitEvent) {
  e.preventDefault();
  if (pieces.length >= most) return;
  pieces.push(blankPiece());
  await tick();
  form?.querySelector<HTMLInputElement>('[data-piece]:last-child input')?.focus();
 }
 const cols = '@xl:grid-cols-[minmax(6rem,1fr)_8.5rem_6.5rem_7rem_2.25rem]';
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-center gap-2">
  <Button variant="ghost" size="sm" onclick={back}><ArrowLeft data-icon="inline-start"/>Batches</Button>
  <h2 class="min-w-0 flex-1 truncate text-lg font-semibold">Purity estimator</h2>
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
     {#each pieces as p (p.id)}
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
       <Button class="justify-self-end" variant="ghost" size="icon" onclick={() => pieces = pieces.filter(x => x.id !== p.id)} aria-label="Remove piece"><Trash2/></Button>
      </div>
     {/each}
     {#if !pieces.length}<p class="label p-6 text-center text-sm">No pieces yet. Add the first one below.</p>{/if}
    </div>
   </div>
   <div class="flex flex-wrap items-center gap-2">
    <Button type="submit" size="sm" variant="outline" disabled={pieces.length >= most}><Plus data-icon="inline-start"/>Add piece</Button>
    {#if pieces.length}<Button size="sm" variant="ghost" onclick={() => pieces = [blankPiece()]}>Clear all</Button>{/if}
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
   {#if create}
    <Button disabled={!counted.length || leftOut > 0} onclick={() => create(counted.map(p => ({ label: p.name.trim(), weightMg: mgOf(p), touchBps: bpsOf(p) })))}><Flame data-icon="inline-start"/>Make a batch of these</Button>
    <p class="label text-xs">Nothing is saved until you create the batch.</p>
   {/if}
  </section>
 </div>
</div>
