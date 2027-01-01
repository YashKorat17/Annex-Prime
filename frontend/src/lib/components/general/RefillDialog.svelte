<script lang="ts" module>
 import type { ERPRecord } from '$lib/types';
 export type RefillTarget = {
  rackId: string;
  rackName: string;
  // What the rack counts, for a rack the app does not hold (the Refill tab lists them without loading the racks).
  rackQty?: ERPRecord['rackQty'];
  productId: string;
  productName: string;
  touchBps: number;
  fromRackId: string;
  fromRackName: string;
  fromTouchBps?: number;
  fromWeightMg: number;
  fromPieces: number;
  shortWeightMg?: number;
  shortPieces?: number;
  metal: string;
 };
</script>
<script lang="ts">
 import { ArrowRightLeft } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import { api, type Reply } from '$lib/api';
 import { fromUnit, isImitation, percent, qtyLabel, rackHolds, settingsOf, toUnit, unitOf, unitStep } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Modal for refilling a normal rack from a temporary rack: shows what the temporary rack holds of that product line
 // and lets the user choose how much to transfer, defaulting to the temporary rack's whole available stock.
 let { store, target, onclose }: { store: WorkspaceStore; target: RefillTarget | null; onclose: () => void } = $props();
 let weight = $state<number | undefined>();
 let pieces = $state<number | undefined>();
 let busy = $state(false);
 let settings = $derived(settingsOf(store.company));
 let imit = $derived(!!target && isImitation(settings, target.metal));
 let wUnit = $derived(target ? unitOf(settings, target.metal) : 'g');
 let toRack = $derived(target ? store.records.find(x => x.kind === 'racks' && x.id === target.rackId) ?? (target.rackQty !== undefined ? { rackQty: target.rackQty } : undefined) : undefined);
 let holds = $derived(toRack ? rackHolds(toRack, imit) : { weight: !!target && (target.fromWeightMg > 0 || target.fromPieces <= 0), pieces: !!target && target.fromPieces > 0 });
 let useWt = $derived(!!target && holds.weight && (target.fromWeightMg > 0 || !holds.pieces));
 let usePcs = $derived(!!target && holds.pieces && target.fromPieces > 0);
 let fromTouch = $derived(target ? target.fromTouchBps ?? target.touchBps : 0);
 let shortMg = $derived(Math.max(0, target?.shortWeightMg ?? 0));
 let shortPcs = $derived(Math.max(0, target?.shortPieces ?? 0));
 let hasShort = $derived(!!target && ((useWt && shortMg > 0 && shortMg < target.fromWeightMg) || (usePcs && shortPcs > 0 && shortPcs < target.fromPieces)));
 // Reset inputs to the temporary rack's whole stock each time a refill target opens.
 $effect(() => {
  const t = target;
  if (!t) return;
  const u = unitOf(settingsOf(store.company), t.metal);
  weight = t.fromWeightMg > 0 ? toUnit(t.fromWeightMg, u) : undefined;
  pieces = t.fromPieces > 0 ? t.fromPieces : undefined;
 });
 let sendWt = $derived(useWt ? Math.max(0, fromUnit(weight, wUnit)) : 0);
 let sendPcs = $derived(usePcs ? Math.max(0, Math.round(pieces || 0)) : 0);
 let leftWt = $derived(target && useWt ? Math.max(0, target.fromWeightMg - sendWt) : 0);
 let leftPcs = $derived(target && usePcs ? Math.max(0, target.fromPieces - sendPcs) : 0);
 const fillWhole = () => {
  if (!target) return;
  weight = target.fromWeightMg > 0 ? toUnit(target.fromWeightMg, wUnit) : undefined;
  pieces = target.fromPieces > 0 ? target.fromPieces : undefined;
 };
 const fillShort = () => {
  if (!target) return;
  weight = useWt ? toUnit(Math.min(shortMg || target.fromWeightMg, target.fromWeightMg), wUnit) : undefined;
  pieces = usePcs ? Math.min(shortPcs || target.fromPieces, target.fromPieces) : undefined;
 };
 async function submit(e: SubmitEvent) {
  e.preventDefault();
  if (!target || busy) return;
  const wt = useWt ? fromUnit(weight, wUnit) : 0;
  const pcs = usePcs ? Math.round(pieces || 0) : 0;
  if (wt < 0 || pcs < 0 || wt + pcs <= 0) { toast.error('Enter a transfer amount above zero'); return; }
  if (useWt && wt > target.fromWeightMg) { toast.error(`Temporary rack holds only ${qtyLabel(target.fromWeightMg, 0)}`); return; }
  if (usePcs && pcs > target.fromPieces) { toast.error(`Temporary rack holds only ${target.fromPieces} pcs`); return; }
  busy = true;
  try {
   const r = await store.after(api<Reply>(`/records/racks/${target.rackId}/refill`, 'POST', {
    fromRackId: target.fromRackId,
    productId: target.productId,
    touchBps: target.touchBps,
    fromTouchBps: fromTouch,
    weightMg: wt,
    pieces: pcs,
   }));
   toast.success(r.message);
   onclose();
  } catch (err) {
   toast.error((err as Error).message);
  } finally {
   busy = false;
  }
 }
</script>

<Dialog.Root open={!!target} onOpenChange={o => { if (!o && !busy) onclose(); }}>
 <Dialog.Content class="sm:max-w-md">
  {#if target}
   <Dialog.Header>
    <Dialog.Title>Refill <span translate="no">{target.rackName}</span></Dialog.Title>
    <Dialog.Description>Transfer <span class="font-medium text-foreground" translate="no">{target.productName}</span>{!imit && target.touchBps ? ` (${percent(target.touchBps)})` : ''} from temporary rack <span class="font-medium text-foreground" translate="no">{target.fromRackName}</span>. Product stock stays the same.</Dialog.Description>
   </Dialog.Header>
   <div class="grid gap-1.5 rounded-md border border-amber-500/40 bg-amber-500/5 p-3 text-sm tabular-nums">
    <div class="flex items-center justify-between gap-2">
     <span class="label">Temporary rack holds</span>
     <span class="font-semibold">{qtyLabel(target.fromWeightMg, target.fromPieces)}{!imit && fromTouch ? ` · ${percent(fromTouch)}` : ''}</span>
    </div>
    {#if !imit && fromTouch !== target.touchBps}
     <div class="text-xs text-amber-700">{percent(fromTouch)} goes on in place of {percent(target.touchBps)}</div>
    {/if}
    {#if shortMg > 0 || shortPcs > 0}
     <div class="flex items-center justify-between gap-2">
      <span class="label">Target rack short</span>
      <span>{qtyLabel(shortMg, shortPcs)}</span>
     </div>
    {/if}
   </div>
   <form class="grid gap-3" onsubmit={submit}>
    <div class="grid gap-3 sm:grid-cols-2">
     {#if useWt}
      <label class={['grid gap-1.5', !usePcs && 'sm:col-span-2']}>
       <span class="label">Transfer weight ({wUnit})</span>
       <Input type="number" min={usePcs ? 0 : unitStep(wUnit)} max={toUnit(target.fromWeightMg, wUnit)} step={unitStep(wUnit)} required={!usePcs} bind:value={weight} autofocus/>
      </label>
     {/if}
     {#if usePcs}
      <label class={['grid gap-1.5', !useWt && 'sm:col-span-2']}>
       <span class="label">Transfer pieces</span>
       <Input type="number" min={useWt ? 0 : 1} max={target.fromPieces} step="1" required={!useWt} bind:value={pieces}/>
      </label>
     {/if}
    </div>
    <div class="flex flex-wrap items-center justify-between gap-2 text-xs">
     <span class="label tabular-nums">Remaining on <span translate="no">{target.fromRackName}</span>: {qtyLabel(leftWt, leftPcs)}</span>
     <div class="flex gap-1.5">
      <Button type="button" size="sm" variant="outline" class="h-7 px-2 text-xs" onclick={fillWhole}>Whole</Button>
      {#if hasShort}<Button type="button" size="sm" variant="outline" class="h-7 px-2 text-xs" onclick={fillShort}>Shortfall</Button>{/if}
     </div>
    </div>
    <div class="flex justify-end gap-2 pt-1">
     <Button type="button" variant="ghost" disabled={busy} onclick={onclose}>Cancel</Button>
     <Button type="submit" disabled={busy || sendWt + sendPcs <= 0}><ArrowRightLeft data-icon="inline-start"/>{busy ? 'Transferring…' : `Transfer ${qtyLabel(sendWt, sendPcs)}`}</Button>
    </div>
   </form>
  {/if}
 </Dialog.Content>
</Dialog.Root>
