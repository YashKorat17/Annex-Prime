<script lang="ts">
 import { untrack } from 'svelte';
 import { ArrowRight, Plus, Warehouse } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import RackPicker from './RackPicker.svelte';
 import type { ERPRecord } from '$lib/types';
 // Where the products ticked on a purchase (or a sales return, which brings stock in too) go: a temporary rack, which keeps
 // overflow stock that refills the others, or a normal one. The bill form uses it, and the page of a saved invoice.
 // racks: the racks of the bill's metal; onmove: puts the ticked products on the chosen one.
 // create (v1.90, for who may change racks) makes a new rack of that kind there and then, and the products go on it. startNew
 // opens it at the new rack's name, and suggest is the name it starts with (the invoice's code).
 let {racks,busy=false,onmove,create,startNew=false,suggest=''}:{racks:ERPRecord[];busy?:boolean;onmove:(rack:ERPRecord)=>void;create?:(name:string,temp:boolean)=>Promise<ERPRecord>;startNew?:boolean;suggest?:string}=$props();
 let type=$state<'temp'|'rack'>(untrack(()=>startNew)?'rack':'temp');let rackId=$state('');
 let fresh=$state(untrack(()=>startNew));let name=$state(untrack(()=>suggest));let making=$state(false);
 let choices=$derived(racks.filter(r=>!!r.temp===(type==='temp')).map(r=>({r,held:0})));
 let rack=$derived(choices.find(x=>x.r.id===rackId)?.r);
 // A rack that has the name already is not made twice: it is chosen instead, for the person to go on with.
 async function make(){
  const n=name.trim();if(!create||making||busy)return;
  if(n.length<2){toast.error('Enter the new rack’s name, at least 2 characters');return}
  const same=racks.find(r=>r.name.trim().toLowerCase()===n.toLowerCase());
  if(same){type=same.temp?'temp':'rack';rackId=same.id;fresh=false;toast.warning(`Rack ${same.name} is there already. Press Go to rack to use it.`);return}
  making=true;
  try{const made=await create(n,type==='temp');name='';fresh=false;rackId=made.id;onmove(made)}catch(e){toast.error((e as Error).message)}finally{making=false}
 }
</script>
<div class="flex w-full flex-wrap items-end gap-2" role="group" aria-label="Put the selected products on a rack">
 <div class="grid gap-1.5"><span class="label">Go to</span>
  <ToggleGroup.Root type="single" variant="outline" size="sm" value={type} onValueChange={v=>{if(!v)return;type=v as 'temp'|'rack';rackId=''}} aria-label="Kind of rack"><ToggleGroup.Item value="temp">Temporary rack</ToggleGroup.Item><ToggleGroup.Item value="rack">Rack</ToggleGroup.Item></ToggleGroup.Root></div>
 {#if fresh&&create}
  <!-- Enter makes the rack; it must not save the bill whose form this may stand in. -->
  <label class="grid w-full gap-1.5 sm:w-72"><span class="label">{type==='temp'?'New temporary rack':'New rack'}</span><Input bind:value={name} maxlength={120} autocomplete="off" placeholder="Rack name" onkeydown={e=>{if(e.key!=='Enter')return;e.preventDefault();e.stopPropagation();void make()}}/></label>
  <Button type="button" size="sm" disabled={busy||making||name.trim().length<2} onclick={make}><Warehouse data-icon="inline-start"/>{making?'Creating…':'Create and go to rack'}</Button>
  <Button type="button" size="sm" variant="ghost" disabled={making} onclick={()=>fresh=false}>Choose a rack</Button>
 {:else}
  {#if choices.length}<RackPicker class="w-full sm:w-72" label={type==='temp'?'Temporary rack':'Rack'} {choices} bind:value={rackId}/>
   <Button type="button" size="sm" disabled={busy||!rack} onclick={()=>{if(rack)onmove(rack)}}>Go to rack<ArrowRight data-icon="inline-end"/></Button>
  {:else}<p class="label min-w-0 flex-1 basis-56 self-center">{type==='temp'?'No temporary rack yet: tick Temporary rack on a rack to make it one.':'No rack in this metal yet.'}</p>{/if}
  {#if create}<Button type="button" size="sm" variant="outline" disabled={busy} onclick={()=>fresh=true}><Plus data-icon="inline-start"/>New rack</Button>{/if}
 {/if}
</div>
