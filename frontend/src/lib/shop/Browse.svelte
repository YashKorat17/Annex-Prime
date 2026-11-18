<script lang="ts">
 import { BadgeCheck, Eye, Flame, LoaderCircle, Search, SearchCheck, ShoppingBag, Sparkles, Star, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import ListingCard from './ListingCard.svelte';
 import { findListings, type Find } from './api';
 import { count } from './format';
 import { sorts, type Listing, type ShopHost, type Sort } from './types';
 // The shop's front: rows ranked each way (rank.go) until someone searches or filters, then one grid of what matches, best first.
 // Verified listings (the root account's, and those root verified) lead every row and every search.
 let {host}:{host:ShopHost}=$props();
 let q=$state(host.query('q')??'');let category=$state(host.query('category')??'');let metal=$state(host.query('metal')??'');
 let sort=$state<Sort>((sorts.some(([v])=>v===host.query('sort'))?host.query('sort'):'trending') as Sort);let sortChosen=$state(!!host.query('sort'));
 let searching=$derived(!!q.trim()||!!category||!!metal||sortChosen);
 const rows=[{title:'Verified by AnnexOne',icon:BadgeCheck,find:{verified:true,sort:'trending'}},{title:'Trending now',icon:Flame,find:{sort:'trending'},ranked:true},{title:'Most ordered',icon:ShoppingBag,find:{sort:'ordered'}},
  {title:'Top rated',icon:Star,find:{sort:'rating'}},{title:'Most viewed',icon:Eye,find:{sort:'viewed'}},{title:'Most searched',icon:SearchCheck,find:{sort:'searched'}},{title:'New arrivals',icon:Sparkles,find:{sort:'new'}}] as {title:string;icon:typeof Star;find:Find;ranked?:boolean}[];
 let home=$state<Listing[][]>([]);let found=$state<Listing[]>([]);let total=$state(0);let busy=$state(false);let error=$state('');
 async function loadHome(){busy=true;error='';try{home=await Promise.all(rows.map(r=>findListings({...r.find,limit:10}).then(x=>x.rows)))}catch(e){error=(e as Error).message}finally{busy=false}}
 const filters=():Find=>({q:q.trim(),category,metal,sort});
 async function search(more=false){busy=true;error='';try{const {rows:got,total:n}=await findListings({...filters(),limit:24,offset:more?found.length:0});found=more?[...found,...got]:got;total=n}catch(e){error=(e as Error).message}finally{busy=false}}
 // Typing waits a moment; the address keeps the search, so Back and a shared link come back to it.
 $effect(()=>{const f=filters(),on=searching;host.news();const t=setTimeout(()=>{
  const p=new URLSearchParams();for(const [k,v] of Object.entries(f))if(v&&(k!=='sort'||sortChosen))p.set(k,String(v));const tab=host.query('tab');if(tab)p.set('tab',tab);
  host.navigate(`/shop${p.size?`?${p}`:''}`,true);if(on)void search();else void loadHome()},on&&f.q?300:0);return()=>clearTimeout(t)});
 function clear(){q='';category='';metal='';sort='trending';sortChosen=false}
</script>

<div class="grid gap-5">
 <div class="grid gap-3 rounded-2xl border bg-gradient-to-br from-black to-neutral-800 p-5 text-white sm:p-7">
  <div><h2 class="text-2xl font-semibold tracking-tight sm:text-3xl">AnnexOne Shop</h2><p class="text-sm text-white/70">Every business on AnnexOne, in one place. Find by name, touch, category or seller; order straight from the maker.</p></div>
  <div class="relative max-w-2xl"><Search class="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"/><Input class="h-11 bg-white pl-9 text-black" aria-label="Search the AnnexOne Shop" maxlength={100} placeholder="Search bangles, 92.5 chain, a seller…" bind:value={q}/></div>
 </div>
 <div class="flex flex-wrap items-center gap-2">
  <div class="flex min-w-0 flex-1 gap-1.5 overflow-x-auto pb-1" role="group" aria-label="Category">
   <Button size="sm" variant={category?'outline':'default'} class="shrink-0 rounded-full" onclick={()=>category=''}>All</Button>
   {#each host.categories as c (c)}<Button size="sm" variant={category===c?'default':'outline'} class="shrink-0 rounded-full" onclick={()=>category=category===c?'':c}>{c}</Button>{/each}
  </div>
  {#if host.metals.length>1}<select class="select w-auto" aria-label="Metal" bind:value={metal}><option value="">Every metal</option>{#each host.metals as m (m)}<option value={m}>{m}</option>{/each}</select>{/if}
  <select class="select w-auto" aria-label="Sort" bind:value={sort} onchange={()=>sortChosen=true}>{#each sorts as [v,label] (v)}<option value={v}>{label}</option>{/each}</select>
  {#if searching}<Button size="sm" variant="ghost" onclick={clear}><X data-icon="inline-start"/>Clear</Button>{/if}
 </div>
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}

 {#if searching}
  <p class="label">{busy&&!found.length?'Searching…':`${count(total,'listing')}${q.trim()?` for “${q.trim()}”`:''}`} · Verified first, then {sorts.find(([v])=>v===sort)?.[1].toLowerCase()}</p>
  {#if found.length}<ul class="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4">{#each found as l (l.id)}<li><ListingCard listing={l}/></li>{/each}</ul>
  {:else if !busy}<div class="grid justify-items-center gap-2 rounded-xl border border-dashed py-14 text-center"><Search class="size-8 text-muted-foreground"/><p class="font-medium">Nothing matches yet</p><p class="label">Try fewer words, another category or every metal.</p></div>{/if}
  {#if found.length<total}<Button variant="outline" class="justify-self-center" disabled={busy} onclick={()=>search(true)}>{#if busy}<LoaderCircle class="animate-spin" data-icon="inline-start"/>{/if}Show more</Button>{/if}
 {:else}
  {#each rows as r,i (r.title)}{@const list=home[i]??[]}
   {#if list.length}<section class="grid gap-2">
    <div class="flex items-center justify-between gap-2"><h3 class="flex items-center gap-2 font-semibold"><r.icon class="size-4"/>{r.title}</h3><Button size="sm" variant="ghost" onclick={()=>{if(r.find.verified){sort='trending'}else{sort=r.find.sort??'trending'};sortChosen=true}}>See all</Button></div>
    <ul class="-mx-1 flex snap-x gap-3 overflow-x-auto px-1 pb-2">{#each list as l,n (l.id)}<li class="w-44 shrink-0 snap-start sm:w-52"><ListingCard listing={l} rank={r.ranked?n+1:undefined}/></li>{/each}</ul>
   </section>{/if}
  {/each}
  {#if !busy&&home.every(x=>!x.length)}<div class="grid justify-items-center gap-2 rounded-xl border border-dashed py-14 text-center"><ShoppingBag class="size-8 text-muted-foreground"/><p class="font-medium">The shop is empty for now</p><p class="label">{host.canSell?'Be the first: list one of your products under Selling.':'Listings from businesses on AnnexOne show here.'}</p></div>{/if}
  {#if busy&&!home.length}<p class="label py-10 text-center">Loading the shop…</p>{/if}
 {/if}
</div>
