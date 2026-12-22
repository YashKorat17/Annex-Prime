<script lang="ts">
 import { ArrowRight } from '@lucide/svelte';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { Button } from '$lib/components/ui/button';
 import RackPicker from './RackPicker.svelte';
 import type { ERPRecord } from '$lib/types';
 // Where the products ticked on a purchase (or a sales return, which brings stock in too) go: a temporary rack, which keeps
 // overflow stock that refills the others, or a normal one. The bill form uses it, and the page of a saved invoice.
 // racks: the racks of the bill's metal; onmove: puts the ticked products on the chosen one.
 let {racks,busy=false,onmove}:{racks:ERPRecord[];busy?:boolean;onmove:(rack:ERPRecord)=>void}=$props();
 let type=$state<'temp'|'rack'>('temp');let rackId=$state('');
 let choices=$derived(racks.filter(r=>!!r.temp===(type==='temp')).map(r=>({r,held:0})));
 let rack=$derived(choices.find(x=>x.r.id===rackId)?.r);
</script>
<div class="flex w-full flex-wrap items-end gap-2" role="group" aria-label="Put the selected products on a rack">
 <div class="grid gap-1.5"><span class="label">Go to</span>
  <ToggleGroup.Root type="single" variant="outline" size="sm" value={type} onValueChange={v=>{if(!v)return;type=v as 'temp'|'rack';rackId=''}} aria-label="Kind of rack"><ToggleGroup.Item value="temp">Temporary rack</ToggleGroup.Item><ToggleGroup.Item value="rack">Rack</ToggleGroup.Item></ToggleGroup.Root></div>
 {#if choices.length}<RackPicker class="w-full sm:w-72" label={type==='temp'?'Temporary rack':'Rack'} {choices} bind:value={rackId}/>
  <Button type="button" size="sm" disabled={busy||!rack} onclick={()=>{if(rack)onmove(rack)}}>Go to rack<ArrowRight data-icon="inline-end"/></Button>
 {:else}<p class="label self-center text-sm">{type==='temp'?'No temporary rack yet: tick Temporary rack on a rack to make it one.':'No rack in this metal yet.'}</p>{/if}
</div>
