<script lang="ts">
 import { Button } from '$lib/components/ui/button';
 import MartPostCard from './MartPostCard.svelte';
 import MartGrid from './MartGrid.svelte';
 import MartViewer from './MartViewer.svelte';
 import { martPath, martPost, martProfile } from '$lib/mart';
 import type { Post } from '$lib/posts.svelte';
 // /p/<id>: one post or reel on its own address (the one shared and indexed), then more from the same business.
 let { id }: { id: string } = $props();
 let post = $state<Post | null>(null); let others = $state<Post[]>([]); let error = $state(''); let open = $state<Post | null>(null);
 $effect(() => { const want = id; error = ''; martPost(want).then(r => { post = r.post; document.title = `${r.company.name} on AnnexMart`; if (r.company.slug) martProfile(r.company.slug).then(p => others = p.items.filter(x => x.id !== want).slice(0, 9)).catch(() => others = []); }).catch(e => error = (e as Error).message); });
</script>
<div class="mx-auto grid max-w-[29rem] gap-8 py-0 sm:py-8">
 {#if error}<div class="grid justify-items-center gap-3 py-20 text-center"><p class="text-lg font-semibold">{error}</p><Button variant="outline" href={martPath('/')}>Back to AnnexMart</Button></div>
 {:else if !post}<p class="label py-20 text-center">Loading…</p>
 {:else}
  <MartPostCard {post}/>
  {#if others.length}<section class="grid gap-3 px-3 sm:px-0"><h2 class="text-muted-foreground text-sm font-semibold">More from <a href={martPath(`/${post.slug}`)} class="text-foreground hover:underline" translate="no">{post.company}</a></h2><MartGrid items={others} open={p => open = p}/></section>{/if}
 {/if}
</div>
{#if open}<MartViewer post={open} close={() => open = null}/>{/if}
