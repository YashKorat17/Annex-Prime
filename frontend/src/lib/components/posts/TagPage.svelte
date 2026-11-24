<script lang="ts">
 import { Hash, Play, Layers } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import Avatar from './Avatar.svelte';
 import PostViewer from './PostViewer.svelte';
 import { getTag, mediaSrc, ago, type Post } from '$lib/posts.svelte';
 // A hashtag's page: the posts and reels that carry it from your company and your network, newest first.
 let {tag,changes=0}:{tag:string;changes?:number}=$props();
 let items=$state<Post[]>([]);let next=$state('');let error=$state('');let loaded=$state(false);let more=$state(false);let open=$state<Post|null>(null);
 async function load(){error='';try{const r=await getTag(tag);items=r.items;next=r.next}catch(e){error=(e as Error).message}finally{loaded=true}}
 $effect(()=>{void [tag,changes];void load()});
 async function loadMore(){more=true;try{const r=await getTag(tag,next);items=[...items,...r.items];next=r.next}catch(e){error=(e as Error).message}finally{more=false}}
 function changed(p:Post|null){if(p){const i=items.findIndex(x=>x.id===p.id);if(i>=0)items[i]={...p,company:items[i].company,logo:items[i].logo}}else void load()}
</script>
<div class="mx-auto max-w-4xl">
 <header class="flex items-center gap-4 border-b pb-5"><span class="grid size-16 place-items-center rounded-full border"><Hash class="size-7"/></span><div><h1 class="text-xl font-semibold" translate="no">#{tag}</h1><p class="label">{items.length}{next?'+':''} {items.length===1?'post':'posts'} from you and your customers and suppliers on AnnexOne</p></div></header>
 {#if error}<p class="text-destructive mt-4" role="alert">{error}</p>{/if}
 {#if !loaded}<p class="label mt-4">Loading…</p>
 {:else}
  <ul class="mt-1 grid grid-cols-3 gap-1">
   {#each items as p (p.id)}<li>
    <button type="button" class="group relative block aspect-square w-full overflow-hidden bg-muted" onclick={()=>open=p} aria-label={`${p.company}: ${p.caption||p.kind}`}>
     {#if p.media[0]?.video&&!p.media[0].thumb}<video src={`${mediaSrc(p)}#t=0.5`} class="size-full object-cover" muted playsinline preload="metadata"></video>{:else}<img src={mediaSrc(p,0,true)} alt="" loading="lazy" class="size-full object-cover"/>{/if}
     <span class="absolute top-1.5 right-1.5 text-white drop-shadow">{#if p.kind==='reel'}<Play class="size-5 fill-white"/>{:else if p.media.length>1}<Layers class="size-5"/>{/if}</span>
     <span class="absolute inset-x-0 bottom-0 flex items-center gap-1.5 bg-gradient-to-t from-black/80 via-black/40 to-transparent p-1.5 pt-4 text-left text-xs text-white opacity-0 transition group-hover:opacity-100 max-sm:opacity-100"><Avatar name={p.company??''} logo={p.logo} size={20}/><span class="truncate"><span translate="no">{p.company}</span> · {ago(p.at)}</span></span>
    </button>
   </li>{:else}<li class="col-span-full py-16 text-center label">No posts with #{tag} yet.</li>{/each}
  </ul>
  {#if next}<div class="grid justify-items-center py-4"><Button variant="outline" disabled={more} onclick={loadMore}>{more?'Loading…':'Show more'}</Button></div>{/if}
 {/if}
</div>
{#if open}<PostViewer post={open} company={{id:open.tid,name:open.company??'',logo:open.logo}} close={()=>open=null} {changed}/>{/if}
