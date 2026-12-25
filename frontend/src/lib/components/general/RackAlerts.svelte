<script lang="ts">
 import { untrack } from 'svelte';
 import { api, type Reply } from '$lib/api';
 import { ArrowRightLeft, Bell, PackagePlus, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import * as Dialog from '$lib/components/ui/dialog';
 import { go } from '$lib/router.svelte';
 import { grams, normalize, piecesOf, qtyLabel, rackLimit, settingsOf, type Company, type ERPRecord } from '$lib/types';
 // The header's alert: racks at or under their low weight, lightest first, each asking to be filled or removed.
 // v1.72: the server lists the low racks alone (at most 50, the metal's), so no page downloads every rack for it. records
 // (the lists in memory) and the metal only say when to ask again: after a save, a live update or a switch of metal.
 let {records,company,metal,writable,remove}:{records:ERPRecord[];company:Company;metal:string;writable:boolean;remove:(r:ERPRecord)=>Promise<void>}=$props();
 let settings=$derived(settingsOf(company));
 let low=$state<ERPRecord[]>([]);let loaded=$state(false);
 // v1.79: a low rack that a temporary rack can refill says so, with the temporary rack's name (the same suggestions as the
 // Racks page, GET /records/racks/refill). Asked only while some rack is low, so a quiet header costs one request, as before.
 let temps=$state<Record<string,{id:string;name:string}[]>>({});
 $effect(()=>{void records;const m=metal;const t=setTimeout(()=>api<{data:ERPRecord[]}>(`/page/racks?filter=low&limit=50&metal=${encodeURIComponent(m)}`).then(r=>{if(m!==metal)return;low=r.data.map(normalize).sort((a,b)=>a.weightMg-b.weightMg);loaded=true
  if(!low.length){temps={};return}
  api<Reply<{rackId:string;fromRackId:string;fromRackName:string}[]>>(`/records/racks/refill?metal=${encodeURIComponent(m)}`).then(f=>{if(m!==metal)return;const by:Record<string,{id:string;name:string}[]>={}
   for(const x of f.data??[]){const list=by[x.rackId]??=[];if(!list.some(y=>y.id===x.fromRackId))list.push({id:x.fromRackId,name:x.fromRackName})}
   temps=by}).catch(()=>{/* the low racks show without their refills */})}).catch(()=>{/* the next change asks again */}),300);return()=>clearTimeout(t)});
 const tempNames=(r:ERPRecord)=>(temps[r.id]??[]).map(x=>x.name).join(', ');
 let refillable=$derived(low.filter(r=>temps[r.id]?.length).length);
 // v1.84: racks with a refill waiting stand on top, as they are the quickest to put right; the rest follow, lightest first.
 let ordered=$derived([...low].sort((a,b)=>Number(!!temps[b.id]?.length)-Number(!!temps[a.id]?.length)||a.weightMg-b.weightMg));
 let open=$state(false);let removing=$state('');let busy=$state(false);
 const held=(r:ERPRecord)=>`${r.weightMg||piecesOf(r.rackItems)?qtyLabel(r.weightMg,piecesOf(r.rackItems)):'Empty'}, low at ${grams(rackLimit(r,settings))}`;
 // Each rack is announced once each time it goes low, per browser, like the low-stock emails. The message leaves by itself; the
 // button with the count stays in the header while a rack is low.
 let known:string[]=[];
 function announce(fresh:ERPRecord[]){const one=fresh.length===1?fresh[0]:undefined;
  toast.warning(one?`Rack ${one.name} is low`:`${fresh.length} racks are low`,{id:'low-racks',description:one?`${held(one)}. ${tempNames(one)?`Temporary rack ${tempNames(one)} can refill it.`:'Fill it or remove it.'}`:'Fill them or remove them.',duration:12000,action:{label:'Fill or remove',onClick:()=>open=true}})}
 // Until the server answered, nothing is known: not that every rack was filled.
 $effect(()=>{if(!loaded)return;const key=`annexprime-low-racks-${company.id}`;
  try{known=JSON.parse(localStorage.getItem(key)||'[]')}catch{/* no storage: this visit's list */}
  const fresh=low.filter(r=>!known.includes(r.id));known=low.map(r=>r.id);
  try{localStorage.setItem(key,JSON.stringify(known))}catch{/* no storage */}
  untrack(()=>{if(!low.length)toast.dismiss('low-racks');else if(fresh.length&&writable)announce(fresh)})});
 function fill(r:ERPRecord){open=false;go(`/racks/${r.id}?fill=1`)}
 async function drop(r:ERPRecord){busy=true;try{await remove(r);removing=''}catch{/* the toast shows why */}finally{busy=false}}
</script>
{#if low.length}<Button variant="outline" aria-label={`${low.length} rack${low.length===1?'':'s'} low on weight`} title="Racks low on weight" onclick={()=>open=true}><Bell data-icon="inline-start"/><span class="hidden max-w-44 truncate lg:inline">{ordered[0].name} · {grams(ordered[0].weightMg)}</span>{#if refillable}<ArrowRightLeft class="size-4 text-amber-600" aria-label={`${refillable} can refill from a temporary rack`}/>{/if}<span class="bg-destructive rounded-full px-1.5 text-xs font-semibold text-white tabular-nums">{low.length}</span></Button>{/if}
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg"><Dialog.Header><Dialog.Title>Racks low on weight</Dialog.Title><Dialog.Description>{writable?'What to do with each one: fill it with stock, or remove the rack.':'These racks need filling or removing. Your role cannot change racks.'}</Dialog.Description></Dialog.Header>
 <ul class="grid gap-2">{#each ordered as r (r.id)}<li class="grid gap-2 rounded-md border p-3">
  <div class="flex flex-wrap items-center justify-between gap-2">
   <a class="min-w-0" href={`/racks/${r.id}`} onclick={()=>open=false}><span class="block truncate font-medium hover:underline">{r.name}</span><span class="label">{held(r)}{r.group?` · ${r.group}`:''}</span></a>
   {#if temps[r.id]?.length}<a class="flex w-full min-w-0 items-center gap-1.5 rounded bg-amber-500/10 px-2 py-1 text-sm text-amber-700 hover:underline" href={`/racks/${r.id}`} title="Refill or dismiss it on the rack's page" onclick={()=>open=false}><ArrowRightLeft class="size-4 shrink-0"/><span class="truncate">Temp refill available from <strong translate="no">{tempNames(r)}</strong></span></a>{/if}
   {#if writable}<div class="flex shrink-0 gap-2"><Button size="sm" onclick={()=>fill(r)}><PackagePlus data-icon="inline-start"/>Fill</Button><Button size="sm" variant="outline" onclick={()=>removing=r.id}><Trash2 data-icon="inline-start"/>Remove</Button></div>{/if}
  </div>
  {#if removing===r.id}<div class="flex flex-wrap items-center gap-2 border-t pt-2"><p class="w-full">Delete rack {r.name}? It disappears from lists but stays saved in the activity log.{r.weightMg?` The ${grams(r.weightMg)} on it stays in product stock, on no rack.`:''}</p><Button size="sm" variant="destructive" disabled={busy} onclick={()=>drop(r)}>{busy?'Deleting…':'Delete'}</Button><Button size="sm" variant="ghost" onclick={()=>removing=''}>Keep</Button></div>{/if}
 </li>{:else}<li class="label">No racks are low.</li>{/each}</ul>
</Dialog.Content></Dialog.Root>
