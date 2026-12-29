<script lang="ts">
 import { untrack } from 'svelte';
 import { Plus, RefreshCw, RotateCcw, Star, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { addMcxExpiry, refreshMcx, removeMcxExpiry, rootMcx, setMcxDefault, type McxMetal, type McxState } from '$lib/root';
 import { mcxDaysTo, mcxInr, mcxPer } from '$lib/mcx';
 import { dateLabel, today, whenLabel } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // MCX expiries (backend mcx.rs): the Gold and Silver contracts every company's MCX price reads, the same for all of them. AnnexOne
 // keeps at least three of each, fetching fresh ones by itself when one passes and once a day; here root fetches them again
 // now, adds a date, removes one (it stays away even when Moneycontrol lists it again) and sets the default contract the
 // prices follow. Only this console can change them: the users' app reads them.
 let {store,locked}:{store:WorkspaceStore;locked:(e:unknown)=>boolean}=$props();
 let st=$state<McxState|null>(null);let loading=$state(true);let busy=$state('');
 let adding=$state<Record<string,string>>({GOLD:'',SILVER:''});
 async function load(){loading=true;try{st=await rootMcx()}catch(e){if(!locked(e))toast.error((e as Error).message)}finally{loading=false}}
 $effect(()=>{void store.changes.root;untrack(()=>void load())});
 // Every change answers with the tab's new state.
 async function act(key:string,call:()=>Promise<{message:string;data:McxState}>){busy=key;try{const r=await call();st=r.data;toast.success(r.message)}catch(e){if(!locked(e))toast.error((e as Error).message)}finally{busy=''}}
 function add(e:SubmitEvent,m:McxMetal){e.preventDefault();const d=adding[m.commodity];if(!d)return;void act(`add-${m.commodity}`,()=>addMcxExpiry(m.commodity,d)).then(()=>{adding[m.commodity]=''})}
 const metals=$derived(st?[st.gold,st.silver]:[]);
 const nameOf=(m:McxMetal)=>m.commodity==='GOLD'?'Gold':'Silver';
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-start justify-between gap-3">
  <p class="label max-w-3xl">The MCX contracts every company's Gold and Silver price reads, the same for all of them. AnnexOne keeps at least {st?.minimum??3} of each: it fetches fresh dates from Moneycontrol by itself when one passes and once a day. Users only see the prices; fetching, adding, removing and the default are yours alone. Every quote Moneycontrol sends is kept whole in the database.</p>
  <Button variant="outline" disabled={!!busy||loading} onclick={()=>act('refresh',refreshMcx)}><RefreshCw data-icon="inline-start" class={busy==='refresh'?'animate-spin':''}/>{busy==='refresh'?'Fetching…':'Re-fetch expiries'}</Button>
 </div>
 {#if !st}<p class="label py-10 text-center">{loading?'Loading…':'The MCX expiries could not be read.'}</p>
 {:else}
  <div class="grid gap-4 lg:grid-cols-2">
   {#each metals as m (m.commodity)}
    <section class="grid min-w-0 content-start gap-3 rounded-2xl border p-4">
     <div class="flex flex-wrap items-start justify-between gap-2">
      <div class="min-w-0"><h3 class="flex items-center gap-1.5 font-semibold"><span class={['metal-dot',m.commodity==='GOLD'?'gold':'silver']}></span>{nameOf(m)} (MCX)</h3>
       <p class="label text-xs">Prices follow {m.shown?dateLabel(m.shown):'no contract yet'}{m.default?' (your default)':' (the nearest)'}{m.fetchedAt?` · fetched ${whenLabel(m.fetchedAt)}`:''} · {m.kept.toLocaleString('en-IN')} quotes kept</p></div>
      {#if m.default}<Button size="sm" variant="ghost" disabled={!!busy} onclick={()=>act(`def-${m.commodity}`,()=>setMcxDefault(m.commodity,''))}><RotateCcw data-icon="inline-start"/>Follow the nearest</Button>{/if}
     </div>
     {#if m.expiries.length<(st.minimum??3)}<p class="rounded-md bg-amber-50 px-3 py-2 text-sm text-amber-900">Only {m.expiries.length} active. AnnexOne asks Moneycontrol for more by itself; you can add a date below.</p>{/if}
     <ul class="grid gap-2">
      {#each m.expiries as x (x.expiryDate)}
       <!-- Gold reads a 10 grams first, as MCX quotes it; Silver a kilogram. Kept quotes are a kilogram (mcx.rs). -->
       {const q=$derived(m.quotes[x.expiryDate])}{const chg=$derived(Number(q?.change))}{const g=$derived(m.commodity==='GOLD'?10:1000)}{const u=$derived(m.commodity==='GOLD'?'10 g':'kg')}
       <li class={['flex flex-wrap items-center gap-x-3 gap-y-2 rounded-md border px-3 py-2',x.default&&'border-black']}>
        <div class="min-w-0 flex-1">
         <div class="flex flex-wrap items-center gap-1.5"><span class="font-medium tabular-nums">{dateLabel(x.expiryDate)}</span><span class="label text-xs">{mcxDaysTo(x.expiryDate)}</span>{#if x.default}<Badge>Default</Badge>{/if}<Badge variant="outline">{x.source==='root'?'Added by you':'Fetched'}</Badge></div>
         {#if q}<div class="label text-xs tabular-nums">{mcxPer(q.lastPrice,g)} / {u} · {m.commodity==='GOLD'?`${mcxInr(q.lastPrice)} / kg`:`${mcxPer(q.lastPrice,10)} / 10 g`} · <span class={chg>0?'text-green-700':chg<0?'text-red-700':''}>{chg>0?'+':chg<0?'−':''}{mcxPer(String(Math.abs(chg)),g)} ({q.perChange}%)</span>{q.updated?` · ${q.updated}`:''}</div>
         {:else}<div class="label text-xs">No quote kept yet</div>{/if}
        </div>
        <div class="flex shrink-0 gap-1">
         {#if !x.default}<Button size="sm" variant="outline" disabled={!!busy} title="Every company's price follows this contract" onclick={()=>act(`def-${m.commodity}`,()=>setMcxDefault(m.commodity,x.expiryDate))}><Star data-icon="inline-start"/>Set default</Button>{/if}
         <Button size="icon-sm" variant="ghost" disabled={!!busy} aria-label={`Remove ${nameOf(m)} ${dateLabel(x.expiryDate)}`} title="Remove this expiry for every company" onclick={()=>act(`del-${m.commodity}-${x.expiryDate}`,()=>removeMcxExpiry(m.commodity,x.expiryDate))}><Trash2/></Button>
        </div>
       </li>
      {:else}<li class="label py-4 text-center">No active expiry. Re-fetch or add one.</li>{/each}
     </ul>
     <form class="flex flex-wrap items-end gap-2" onsubmit={e=>add(e,m)}>
      <label class="field min-w-0 flex-1"><span class="label">Add an expiry date</span><Input type="date" min={today()} required bind:value={adding[m.commodity]}/></label>
      <Button type="submit" disabled={!!busy||!adding[m.commodity]}><Plus data-icon="inline-start"/>{busy===`add-${m.commodity}`?'Checking…':'Add'}</Button>
     </form>
     {#if m.removed.length}<div class="grid gap-1.5 border-t pt-3"><span class="label text-xs">Removed by you; they stay away even when Moneycontrol lists them</span><div class="flex flex-wrap gap-1.5">{#each m.removed as d (d)}<span class="inline-flex items-center gap-1 rounded-full border py-0.5 pr-0.5 pl-2 text-xs tabular-nums">{dateLabel(d)}<Button size="sm" variant="ghost" class="h-6 rounded-full px-2 text-xs" disabled={!!busy} onclick={()=>act(`add-${m.commodity}`,()=>addMcxExpiry(m.commodity,d))}>Add back</Button></span>{/each}</div></div>{/if}
    </section>
   {/each}
  </div>
 {/if}
</div>
