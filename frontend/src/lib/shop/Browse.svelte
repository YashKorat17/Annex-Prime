<script lang="ts">
 import { BadgeCheck, Eye, Flame, LoaderCircle, Plus, Search, SearchCheck, ShoppingBag, Sparkles, Star, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import ListingCard from './ListingCard.svelte';
 import { findListings, type Find } from './api';
 import { visible } from './visible';
 import { count } from './format';
 import { sorts, type Listing, type ShopHost, type Sort } from './types';
 // The shop's front: rows ranked each way (rank.go) until someone searches or filters, then one grid of what matches, best first.
 // Verified listings (the root account's, and those root verified) lead every row and every search. Nothing is fetched before it is needed:
 // each row loads as it scrolls near the screen, and a search fetches its next page as the end of the grid comes near. The categories a
 // person chose on their first visit open the front with a row of their own. A small shop shows its few listings once, in one grid.
 let {host}:{host:ShopHost}=$props();
 let q=$state(host.query('q')??'');let category=$state(host.query('category')??'');let metal=$state(host.query('metal')??'');
 let sort=$state<Sort>((sorts.some(([v])=>v===host.query('sort'))?host.query('sort'):'trending') as Sort);let sortChosen=$state(!!host.query('sort'));
 let searching=$derived(!!q.trim()||!!category||!!metal||sortChosen);
 const forYou=host.interests.length?[{title:host.interests.length<4?`For you: ${host.interests.join(', ')}`:'For you',icon:Sparkles,find:{cats:host.interests.join(','),sort:'trending'}}]:[];
 const rows=[...forYou,{title:'Verified by AnnexOne',icon:BadgeCheck,find:{verified:true,sort:'trending'}},{title:'Trending now',icon:Flame,find:{sort:'trending'},ranked:true},{title:'Most ordered',icon:ShoppingBag,find:{sort:'ordered'}},
  {title:'Top rated',icon:Star,find:{sort:'rating'}},{title:'Most viewed',icon:Eye,find:{sort:'viewed'}},{title:'Most searched',icon:SearchCheck,find:{sort:'searched'}},{title:'New arrivals',icon:Sparkles,find:{sort:'new'}}] as {title:string;icon:typeof Star;find:Find;ranked?:boolean}[];
 // home[i]: undefined until row i scrolls near the screen; asked once per showing of the front (round grows when it reloads).
 let home=$state<(Listing[]|undefined)[]>([]);let found=$state<Listing[]>([]);let total=$state(0);let busy=$state(false);let error=$state('');let round=$state(0);
 let asked=new Set<string>();
 // A small shop (up to small listings) has no rows: every row would hold the same few listings. It shows them once, in a grid.
 const small=12;
 let catalog=$state<{rows:Listing[];total:number}|undefined>();
 async function loadHome(){home=rows.map(()=>undefined);asked=new Set();const r=++round;catalog=undefined;
  try{const got=await findListings({sort:'trending',limit:small});if(r===round)catalog=got}catch(e){if(r===round){catalog={rows:[],total:0};error=(e as Error).message}}}
 // A row whose every listing a row above already shows says nothing new, so it stays off.
 let repeats=$derived.by(()=>{const seen=new Set<string>();return home.map(list=>{if(!list?.length)return false;if(list.every(l=>seen.has(l.id)))return true;for(const l of list)seen.add(l.id);return false})});
 // The categories with something listed, from the small shop's own listings, so a chip never opens an empty grid.
 let chips=$derived(catalog&&catalog.total<=small?host.categories.filter(c=>catalog!.rows.some(l=>l.category===c)):host.categories);
 async function loadRow(i:number){const key=`${round}:${i}`;if(asked.has(key))return;asked.add(key);const r=round;
  try{const got=(await findListings({...rows[i].find,limit:10})).rows;if(r===round)home[i]=got}catch(e){if(r===round){home[i]=[];error=(e as Error).message}}}
 let end=$state<HTMLElement>();
 // Near the end of the grid: the next page, and again while the end stays in view (a tall screen).
 function more(){if(busy||found.length>=total)return;void search(true).then(()=>requestAnimationFrame(()=>{const r=end?.getBoundingClientRect();if(r&&r.top<innerHeight+400)more()}))}
 const filters=():Find=>({q:q.trim(),category,metal,sort});
 async function search(more=false):Promise<void>{busy=true;error='';try{const {rows:got,total:n}=await findListings({...filters(),limit:24,offset:more?found.length:0});found=more?[...found,...got]:got;total=n}catch(e){error=(e as Error).message}finally{busy=false}}
 // Typing waits a moment; the address keeps the search, so Back and a shared link come back to it.
 $effect(()=>{const f=filters(),on=searching;host.news();const t=setTimeout(()=>{
  const p=new URLSearchParams();for(const [k,v] of Object.entries(f))if(v&&(k!=='sort'||sortChosen))p.set(k,String(v));const tab=host.query('tab');if(tab)p.set('tab',tab);
  host.navigate(`/shop${p.size?`?${p}`:''}`,true);if(on)void search();else void loadHome()},on&&f.q?300:0);return()=>clearTimeout(t)});
 function clear(){q='';category='';metal='';sort='trending';sortChosen=false}
</script>

<div class="grid gap-5">
 <div class="relative grid gap-4 overflow-hidden rounded-2xl bg-gradient-to-br from-black via-neutral-900 to-neutral-700 p-5 text-white sm:p-8">
  <div class="pointer-events-none absolute -top-20 -right-16 size-64 rounded-full bg-white/5 blur-2xl"></div>
  <div class="relative grid gap-1"><p class="inline-flex items-center gap-1.5 text-xs font-medium tracking-wide text-white/60 uppercase"><ShoppingBag class="size-3.5"/>AnnexOne Shop</p>
   <h2 class="text-2xl font-semibold tracking-tight sm:text-3xl">Order straight from the maker</h2>
   <p class="max-w-xl text-sm text-white/70">Every business on AnnexOne, in one place. Find by name, touch, category or seller.</p></div>
  <div class="relative max-w-2xl"><Search class="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"/><Input class="h-11 bg-white pl-9 text-black" aria-label="Search the AnnexOne Shop" maxlength={100} placeholder="Search bangles, 92.5 chain, a seller…" bind:value={q}/></div>
  {#if catalog&&catalog.total>0}<p class="relative text-xs text-white/60">{count(catalog.total,'listing')} on the shop</p>{/if}
 </div>
 <div class="flex flex-wrap items-center gap-2">
  <div class="no-scrollbar flex min-w-0 flex-1 gap-1.5 overflow-x-auto" role="group" aria-label="Category">
   <Button size="sm" variant={category?'outline':'default'} class="shrink-0 rounded-full" onclick={()=>category=''}>All</Button>
   {#each chips as c (c)}<Button size="sm" variant={category===c?'default':'outline'} class="shrink-0 rounded-full" onclick={()=>category=category===c?'':c}>{c}</Button>{/each}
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
  {#if found.length<total}<div bind:this={end} use:visible={{fn:more,once:false}} class="grid justify-items-center py-4">{#if busy}<LoaderCircle class="size-5 animate-spin text-muted-foreground"/>{:else}<Button variant="outline" onclick={more}>Show more</Button>{/if}</div>{/if}
 {:else if catalog===undefined}
  <ul class="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4" aria-busy="true">{#each Array(4) as _,k (k)}<li class="aspect-[3/4] animate-pulse rounded-xl bg-muted"></li>{/each}</ul>
 {:else if !catalog.total}
  <div class="grid justify-items-center gap-2 rounded-xl border border-dashed py-14 text-center"><ShoppingBag class="size-8 text-muted-foreground"/><p class="font-medium">The shop is empty for now</p><p class="label">{host.canSell?'Be the first: list one of your products.':'Listings from businesses on AnnexOne show here.'}</p>{#if host.canSell}<Button size="sm" href="/shop/new"><Plus data-icon="inline-start"/>List a product</Button>{/if}</div>
 {:else if catalog.total<=small}
  <section class="grid gap-3">
   <div class="flex items-center justify-between gap-2"><h3 class="flex items-center gap-2 font-semibold"><Flame class="size-4"/>Everything on the shop <span class="label font-normal">{count(catalog.total,'listing')}</span></h3></div>
   <ul class="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4">
    {#each catalog.rows as l (l.id)}<li><ListingCard listing={l}/></li>{/each}
    {#if host.canSell&&catalog.total<8}<li><a href="/shop/new" class="grid h-full min-h-56 place-items-center rounded-xl border border-dashed p-4 text-center transition hover:border-black hover:bg-muted/50"><span class="grid justify-items-center gap-2"><span class="grid size-10 place-items-center rounded-full bg-black text-white"><Plus class="size-5"/></span><span class="font-medium">List your product</span><span class="label text-xs">Buyers from every business on AnnexOne see it here.</span></span></a></li>{/if}
   </ul>
  </section>
 {:else}
  {#each rows as r,i (`${round}:${r.title}`)}{@const list=home[i]}
   {#if list===undefined}<section class="grid gap-2" use:visible={{fn:()=>loadRow(i)}}><h3 class="flex items-center gap-2 font-semibold"><r.icon class="size-4"/>{r.title}</h3><div class="flex gap-3 overflow-hidden pb-2">{#each Array(5) as _,k (k)}<div class="aspect-[3/4] w-44 shrink-0 animate-pulse rounded-xl bg-muted sm:w-52"></div>{/each}</div></section>
   {:else if list.length&&!repeats[i]}<section class="grid gap-2">
    <div class="flex items-center justify-between gap-2"><h3 class="flex items-center gap-2 font-semibold"><r.icon class="size-4"/>{r.title}</h3><Button size="sm" variant="ghost" onclick={()=>{if(r.find.cats&&host.interests.length===1)category=host.interests[0];sort=r.find.verified||r.find.cats?'trending':r.find.sort??'trending';sortChosen=true}}>See all</Button></div>
    <ul class="no-scrollbar -mx-1 flex snap-x gap-3 overflow-x-auto px-1 pb-2">{#each list as l,n (l.id)}<li class="w-44 shrink-0 snap-start sm:w-52"><ListingCard listing={l} rank={r.ranked?n+1:undefined}/></li>{/each}</ul>
   </section>{/if}
  {/each}
 {/if}
</div>
