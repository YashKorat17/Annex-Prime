<script lang="ts">
 import { untrack } from 'svelte';
 import { Gauge } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import * as Dialog from '$lib/components/ui/dialog';
 import { go } from '$lib/router.svelte';
 import PriorityBadge from './PriorityBadge.svelte';
 import { grams, lowRanges, rangeLabel, type Company, type ERPRecord, type Metal } from '$lib/types';
 // The header's alert for range groups at their minimum or less, the most urgent first (Products → Range groups).
 let {records,company,metal}:{records:ERPRecord[];company:Company;metal:Metal}=$props();
 let low=$derived(lowRanges(company,records,metal));
 let open=$state(false);
 // Each group is announced once each time it goes low, per browser, like the low-stock emails.
 let known:string[]=[];
 // No records yet means the workspace is still loading, not that every group was filled.
 $effect(()=>{if(!records.length)return;const key=`annexprime-low-ranges-${company.id}`;
  try{known=JSON.parse(localStorage.getItem(key)||'[]')}catch{/* no storage: this visit's list */}
  const fresh=low.filter(v=>!known.includes(v.group.id));known=[...new Set([...known.filter(id=>!(company.rangeGroups??[]).some(g=>g.id===id&&g.metal===metal)),...low.map(v=>v.group.id)])];
  try{localStorage.setItem(key,JSON.stringify(known))}catch{/* no storage */}
  untrack(()=>{if(!low.length)toast.dismiss('low-ranges');else if(fresh.length){const one=fresh.length===1?fresh[0]:undefined;
   toast.warning(one?`${one.group.name} is low`:`${fresh.length} range groups are low`,{id:'low-ranges',description:one?`${grams(one.held)} at touch ${rangeLabel(one.group)}, minimum ${grams(one.min)}.`:'They hold their minimum stock or less.',duration:Number.POSITIVE_INFINITY,action:{label:'Show',onClick:()=>open=true}})}})});
 function show(){open=false;go('/products?tab=range')}
</script>
{#if low.length}<Button variant="outline" aria-label={`${low.length} range group${low.length===1?'':'s'} low`} title="Range groups at their minimum or less" onclick={()=>open=true}><Gauge data-icon="inline-start"/><span class="hidden max-w-44 truncate lg:inline">{low[0].group.name} · {grams(low[0].held)}</span><span class="bg-destructive rounded-full px-1.5 text-xs font-semibold text-white tabular-nums">{low.length}</span></Button>{/if}
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg"><Dialog.Header><Dialog.Title>Range groups low</Dialog.Title><Dialog.Description>These hold their minimum stock or less at the touches in their range. The biggest gap comes first.</Dialog.Description></Dialog.Header>
 <ul class="grid gap-2">{#each low as v (v.group.id)}<li class="flex flex-wrap items-center justify-between gap-2 rounded-md border p-3">
  <span class="min-w-0"><span class="block truncate font-medium">{v.group.name}</span><span class="label tabular-nums">Touch {rangeLabel(v.group)} · {grams(v.held)} of {grams(v.min)} · short {grams(v.min-v.held)}</span></span>
  <PriorityBadge held={v.held} min={v.min}/>
 </li>{:else}<li class="label">No range group is low.</li>{/each}</ul>
 <div class="flex justify-end"><Button onclick={show}>Open range groups</Button></div>
</Dialog.Content></Dialog.Root>
