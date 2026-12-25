<script lang="ts">
 import { onDestroy, onMount, untrack } from 'svelte';
 import { Scale, Settings2, Plug, Unplug } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { printing } from '$lib/printready.svelte';
 import { scale, type ScaleField } from '$lib/scale.svelte';
 import { desktop } from '$lib/desktop';
 import { hasFeature, toUnit, unitWeight, type WeightUnit } from '$lib/types';

 let {
  onF9,
  unit = 'g',
  allowPieces = true,
  compact = false,
 }: {
  onF9?: () => void;
  unit?: WeightUnit;
  allowPieces?: boolean;
  compact?: boolean;
 } = $props();

 let settingsOpen = $state(false);
 let stopScale: (() => void) | null = null;

 onMount(() => {
  if (hasFeature('printing')) {
   stopScale = scale.acquire();
  }
 });
 onDestroy(() => {
  stopScale?.();
  stopScale = null;
 });

 let onlineDevices = $derived(printing.devices.filter(d => d.connected && d.online && (d.ports?.length || d.portConfig?.open)));
 let openDevice = $derived(onlineDevices.find(d => d.portConfig?.open));
 let targetDevice = $derived(openDevice ?? onlineDevices[0]);
 const activePortOf = (d: (typeof printing.devices)[number]) => d.portConfig?.open ? d.portConfig.port : (d.ports?.length ? (d.portConfig?.port && d.ports.includes(d.portConfig.port) ? d.portConfig.port : d.ports[0]) : (d.portConfig?.port || 'COM port'));

 let rawMg = $derived(scale.rawWeightMg());
 let netMg = $derived(scale.deductedWeightMg());
 let pieces = $derived(scale.piecesCount());
 let unitWtMg = $derived(scale.unitWeightMg());

 const fmt = (mg: number) => unit === 'kg' ? `${(mg / 1_000_000).toFixed(4)} kg` : `${(mg / 1000).toFixed(3)} g`;
 const f9Label: Record<ScaleField, string> = { weight: 'Weight', pieces: 'Pieces (pcs)', unitWeight: 'Unit weight' };

 function onKey(e: KeyboardEvent) {
  if (e.key === 'F10' && hasFeature('printing')) {
   e.preventDefault();
   settingsOpen = !settingsOpen;
  }
 }

 export function openSettings() {
  settingsOpen = true;
 }
 // F10 (or its button) reads the ports again as it opens: the Open / Closed it shows is what AnnexOne Desktop reported last.
 $effect(() => { if (settingsOpen) untrack(() => void scale.refreshDevices()); });
</script>

<svelte:window onkeydown={onKey} />

{#if hasFeature('printing')}
 <div class={['flex flex-wrap items-center gap-1.5 rounded-md border bg-muted/40 px-2.5 py-1.5 text-xs', compact && 'py-1']}>
  <Scale class="size-3.5 shrink-0 text-muted-foreground" />
  {#if openDevice}
   <span class="inline-flex items-center gap-1 rounded-full border border-emerald-200 bg-emerald-50 px-2 py-0.5 font-medium text-emerald-700">
    <span class="size-1.5 rounded-full bg-emerald-500 animate-pulse"></span>
    {openDevice.portConfig?.port || 'Scale'} Open
   </span>
  {:else if targetDevice}
   <Button type="button" size="xs" variant="outline" class="h-6 gap-1 px-2 text-xs" disabled={scale.portBusy} onclick={() => void scale.setPort(targetDevice!, 'open')}>
    <Plug class="size-3" />{scale.portBusy ? 'Opening…' : `Open ${activePortOf(targetDevice)}`}
   </Button>
  {:else}
   <span class="text-muted-foreground">No scale computer online</span>
  {/if}

  {#if netMg !== null}
   <span class="font-medium tabular-nums">
    {fmt(netMg)}
    {#if scale.deductMg > 0 && rawMg !== null}
     <span class="font-normal text-muted-foreground">({fmt(rawMg)} − {toUnit(scale.deductMg, unit)}{unit})</span>
    {/if}
    {#if pieces !== null} · {pieces} pcs{/if}
    {#if unitWtMg !== null} · UW {fmt(unitWtMg)}{/if}
   </span>
  {:else if pieces !== null}
   <span class="font-medium tabular-nums">{pieces} pcs</span>
  {:else if scale.connected}
   <span class="text-muted-foreground">Waiting for scale…</span>
  {/if}

  <div class="ml-auto flex items-center gap-1">
   {#if onF9}
    <Button type="button" size="xs" variant="secondary" class="h-6 gap-1 px-2 text-xs font-medium" disabled={!scale.isLive} onclick={onF9} title={`Insert ${f9Label[scale.prefs.f9Field].toLowerCase()} (F9)`}>
     {f9Label[scale.prefs.f9Field]} (F9)
    </Button>
   {/if}
   <Button type="button" size="xs" variant="ghost" class="h-6 gap-1 px-2 text-xs" onclick={() => (settingsOpen = true)} title="Scale settings: F9 field, auto-deduction & port (F10)">
    <Settings2 class="size-3" />F10
   </Button>
  </div>
 </div>
{/if}

<Dialog.Root bind:open={settingsOpen}>
 <Dialog.Content class="sm:max-w-md">
  <Dialog.Header>
   <Dialog.Title class="flex items-center gap-2"><Scale class="size-4" />Scale &amp; F9 Settings</Dialog.Title>
   <Dialog.Description>Choose what F9 fills when pressed, set weight auto-deduction, or open/close your COM port.</Dialog.Description>
  </Dialog.Header>
  <div class="grid gap-4">
   <div class="grid gap-1.5">
    <span class="label">When F9 is pressed, get</span>
    <ToggleGroup.Root type="single" variant="outline" size="sm" value={scale.prefs.f9Field} onValueChange={(v) => { if (v) { scale.prefs.f9Field = v as ScaleField; scale.savePrefs(); } }} aria-label="F9 input value">
     <ToggleGroup.Item value="weight" class="px-3">Weight</ToggleGroup.Item>
     {#if allowPieces}<ToggleGroup.Item value="pieces" class="px-3">Pieces (pcs)</ToggleGroup.Item>{/if}
     <ToggleGroup.Item value="unitWeight" class="px-3">Unit weight</ToggleGroup.Item>
    </ToggleGroup.Root>
    <p class="label">Use Piece / Counting scale modes in AnnexOne Desktop if your scale sends Unit weight or Pieces alongside Weight.</p>
   </div>

   <label class="field">
    <span class="label">Auto-deduction from incoming weight (g)</span>
    <Input type="number" min="0" step="0.001" placeholder="0.000" bind:value={scale.prefs.deductionG} oninput={() => scale.savePrefs()} />
    <span class="label">
     Automatically deducted from every weight reading as it comes in from the scale.
     {#if rawMg !== null && scale.deductMg > 0}
      Preview: {fmt(rawMg)} − {(scale.deductMg / 1000).toFixed(3)} g = <strong>{fmt(scale.applyDeduction(rawMg))}</strong>
     {:else if scale.deductMg > 0}
      Active deduction: {unitWeight(scale.deductMg, unit)}.
     {/if}
    </span>
   </label>

   <div class="grid gap-1.5 border-t pt-3">
    <span class="label">COM Port</span>
    {#if onlineDevices.length === 0}
     <p class="label">No AnnexOne Desktop computer with a COM port is currently online. Open AnnexOne Desktop and sign it in to control its port here.</p>
    {:else}
     <div class="grid gap-2">
      {#each onlineDevices as d (d.id)}
       {const isOpen = $derived(!!d.portConfig?.open)}
       <div class="flex items-center justify-between gap-2 rounded-md border px-3 py-2 text-sm">
        <div class="min-w-0">
         <div class="truncate font-medium">{d.name}</div>
         <div class="label truncate">{activePortOf(d)} · {isOpen ? 'Open' : 'Closed'}</div>
        </div>
        {#if isOpen}
         <Button type="button" size="sm" variant="outline" class="text-destructive" disabled={scale.portBusy} onclick={() => void scale.setPort(d, 'close')}>
          <Unplug data-icon="inline-start" />Close Port
         </Button>
        {:else}
         <Button type="button" size="sm" disabled={scale.portBusy} onclick={() => void scale.setPort(d, 'open')}>
          <Plug data-icon="inline-start" />Open Port
         </Button>
        {/if}
       </div>
      {/each}
     </div>
    {/if}
   </div>
  </div>
  <Dialog.Footer class="flex-wrap justify-between gap-2 sm:justify-between">
   {#if desktop}
    <Button type="button" variant="outline" onclick={() => desktop?.settings('scale')}>
     <Settings2 class="size-4" />Desktop Device Settings
    </Button>
   {:else}
    <span></span>
   {/if}
   <Button type="button" onclick={() => { scale.savePrefs(); settingsOpen = false; }}>Done</Button>
  </Dialog.Footer>
 </Dialog.Content>
</Dialog.Root>
