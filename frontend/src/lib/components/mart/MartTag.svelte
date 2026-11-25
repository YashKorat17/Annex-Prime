<script lang="ts">
 import { Button } from '$lib/components/ui/button';
 import MartGrid from './MartGrid.svelte';
 import MartViewer from './MartViewer.svelte';
 import { martTag } from '$lib/mart';
 import type { Post } from '$lib/posts.svelte';
 // /m/tags/<tag>: the posts and reels of public profiles with a hashtag, newest first.
 let {tag}:{tag:string}=$props();
 let items=$state<Post[]>([]);let next=$state('');let error=$state('');let loaded=$state(false);let open=$state<Post|null>(null);let more=$state(false);
 $effect(()=>{const t=tag;document.title=`#${t} · AnnexMart`;loaded=false;martTag(t).then(r=>{items=r.items;next=r.next}).catch(e=>error=(e as Error).message).finally(()=>loaded=true)});
 async function loadMore(){more=true;try{const r=await martTag(tag,next);items=[...items,...r.items];next=r.next}catch(e){error=(e as Error).message}finally{more=false}}
</script>
<div class="mx-auto grid max-w-5xl gap-4 px-3 py-6 sm:px-6 sm:py-8"><h1 class="text-2xl font-semibold" translate="no">#{tag}</h1>
 {#if error}<p class="text-destructive">{error}</p>{:else if !loaded}<p class="label">Loading…</p>{:else if !items.length}<p class="label py-12 text-center">Nothing with #{tag} yet.</p>{:else}<MartGrid {items} open={p=>open=p}/>{/if}
 {#if next}<div class="grid justify-items-center"><Button variant="outline" disabled={more} onclick={loadMore}>{more?'Loading…':'Show more'}</Button></div>{/if}
</div>
{#if open}<MartViewer post={open} close={()=>open=null}/>{/if}
