<script lang="ts">
 import { Grid3x3, Clapperboard, Gem, Lock, ExternalLink, Share2, Hash } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import Avatar from '$lib/components/posts/Avatar.svelte';
 import Verified from '$lib/components/posts/Verified.svelte';
 import MartGrid from './MartGrid.svelte';
 import MartViewer from './MartViewer.svelte';
 import { martProfile, martProducts, martLogo, martImage, martPath, type MartProfile } from '$lib/mart';
 import { askSignIn } from '$lib/martgate.svelte';
 import type { MartProduct, Post } from '$lib/posts.svelte';
 // /m/<slug>: a business's public AnnexMart profile, for anyone and for search engines (the API writes its title, description and text
 // into the page too). Posts, reels and the products it shows; a private profile shows only who it is. Following, messaging and sharing
 // ask a visitor to sign in to AnnexOne (martgate), which opens the business there.
 let {slug}:{slug:string}=$props();
 let p=$state<MartProfile|null>(null);let error=$state('');let tab=$state<'all'|'reel'|'products'>('all');let products=$state<MartProduct[]|null>(null);let open=$state<Post|null>(null);let more=$state(false);
 $effect(()=>{void [slug,tab==='products'?'':tab];error='';martProfile(slug,{kind:tab==='reel'?'reel':''}).then(x=>{p=x;document.title=`${x.company.name} (@${x.company.slug}) · AnnexMart`}).catch(e=>error=(e as Error).message)});
 $effect(()=>{if(tab==='products'&&!products)martProducts(slug).then(x=>products=x).catch(()=>products=[])});
 async function loadMore(){if(!p?.next)return;more=true;try{const x=await martProfile(slug,{kind:tab==='reel'?'reel':'',before:p.next});p.items=[...p.items,...x.items];p.next=x.next}catch(e){toast.error((e as Error).message)}finally{more=false}}
 const tabs:['all'|'reel'|'products',string,typeof Grid3x3][]=[['all','Posts',Grid3x3],['reel','Reels',Clapperboard],['products','Products',Gem]];
</script>
{#if error}<div class="grid justify-items-center gap-2 px-4 py-16 text-center"><p class="text-lg font-semibold">{error}</p><Button variant="outline" href={martPath('/')}>AnnexMart</Button></div>
{:else if !p}<p class="label py-10 text-center">Loading…</p>
{:else}
 <article class="mx-auto max-w-4xl px-3 py-6 sm:px-6 sm:py-8">
  <header class="flex flex-wrap items-center gap-5 border-b pb-6 sm:gap-10 sm:px-6">
   <Avatar name={p.company.name} src={martLogo(p.company.slug,p.company.logo)} size={112}/>
   <div class="grid min-w-0 flex-1 gap-3">
    <div class="flex flex-wrap items-center gap-2"><h1 class="flex min-w-0 items-center gap-1.5 truncate text-xl font-semibold" translate="no">{p.company.name}{#if p.company.verified}<Verified size={20}/>{/if}</h1><span class="label" translate="no">@{p.company.slug}</span></div>
    <div class="flex flex-wrap gap-2"><Button size="sm" class="bg-[#0095f6] px-5 text-white hover:bg-[#1877f2]" onclick={()=>askSignIn(`follow ${p!.company.name}`,`/profile/${p!.company.id}`)}>Follow</Button><Button size="sm" variant="secondary" onclick={()=>askSignIn(`message ${p!.company.name}`,`/chat/${p!.company.id}`)}>Message</Button><Button size="sm" variant="secondary" onclick={()=>askSignIn('share this profile',`/profile/${p!.company.id}`)}><Share2 data-icon="inline-start"/>Share</Button></div>
    <ul class="flex flex-wrap gap-x-6 gap-y-1 text-sm"><li><b class="tabular-nums">{p.posts+p.reels}</b> posts</li><li><b class="tabular-nums">{p.followers}</b> followers</li><li><b class="tabular-nums">{p.following}</b> following</li><li><b class="tabular-nums">{p.reels}</b> reels</li>{#if p.products}<li><b class="tabular-nums">{p.products}</b> products</li>{/if}</ul>
    {#if p.bio}<p class="max-w-prose text-sm whitespace-pre-line" translate="no">{p.bio}</p>{/if}
    {#if p.link}<a href={p.link} target="_blank" rel="noopener nofollow" class="inline-flex items-center gap-1 truncate text-sm font-medium text-blue-700 hover:underline" translate="no"><ExternalLink class="size-3.5"/>{p.link.replace(/^https?:\/\//,'').replace(/\/$/,'')}</a>{/if}
    {#if p.company.city}<p class="label" translate="no">{[p.company.city,p.company.state].filter(Boolean).join(', ')}</p>{/if}
    {#if p.tags.length}<div class="flex flex-wrap gap-1.5">{#each p.tags as t (t.tag)}<a href={martPath(`/tags/${encodeURIComponent(t.tag)}`)} class="hover:bg-muted inline-flex items-center gap-0.5 rounded-full border px-2 py-0.5 text-xs"><Hash class="size-3"/><span translate="no">{t.tag}</span></a>{/each}</div>{/if}
   </div>
  </header>
  {#if p.private}<div class="grid justify-items-center gap-2 py-16 text-center"><span class="grid size-16 place-items-center rounded-full border"><Lock class="size-7"/></span><p class="text-lg font-semibold">This profile is private</p><p class="label max-w-sm">Its posts and reels show to the businesses it follows on AnnexOne.</p></div>
  {:else}
   <nav class="flex justify-center gap-8 border-b text-sm" aria-label="Show">{#each tabs as [value,label,Icon] (value)}<button type="button" class={['-mb-px flex items-center gap-1.5 border-t-2 px-2 py-3 font-medium uppercase tracking-wide',tab===value?'border-foreground':'border-transparent text-muted-foreground']} aria-pressed={tab===value} onclick={()=>tab=value}><Icon class="size-4"/>{label}</button>{/each}</nav>
   {#if tab==='products'}
    {#if !products}<p class="label py-10 text-center">Loading products…</p>
    {:else}<ul class="mt-3 grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4">{#each products as x (x.id)}<li class="overflow-hidden rounded-lg border"><div class="aspect-square bg-muted">{#if x.images[0]}<img src={martImage(p.company.slug??slug,x.images[0])} alt={x.name} loading="lazy" class="size-full object-cover"/>{:else}<span class="grid size-full place-items-center"><Gem class="text-muted-foreground size-8"/></span>{/if}</div><div class="grid gap-0.5 p-2.5"><h3 class="truncate text-sm font-medium" translate="no">{x.name}</h3><span class="label truncate text-xs">{[x.category,x.metal,x.purity].filter(Boolean).join(' · ')}</span>{#if x.notes}<p class="label line-clamp-2 text-xs">{x.notes}</p>{/if}</div></li>{:else}<li class="label col-span-full py-12 text-center">No products shown yet.</li>{/each}</ul>{/if}
   {:else}
    <div class="mt-1">{#if p.items.length}<MartGrid items={p.items} tall={tab==='reel'} open={x=>open=x}/>{:else}<p class="label py-16 text-center">{tab==='reel'?'No reels yet.':'No posts yet.'}</p>{/if}</div>
    {#if p.next}<div class="grid justify-items-center py-4"><Button variant="outline" disabled={more} onclick={loadMore}>{more?'Loading…':'Show more'}</Button></div>{/if}
   {/if}
  {/if}
 </article>
{/if}
{#if open}<MartViewer post={open} close={()=>open=null}/>{/if}
