<script lang="ts">
 import { onMount } from 'svelte';
 import { Plus } from '@lucide/svelte';
 import Avatar from './Avatar.svelte';
 import Composer from './Composer.svelte';
 import { stories, loadStories, openStories } from '$lib/posts.svelte';
 // The overview's row of stories: the company's own first (its + adds one), then its network's and the businesses it follows, the ones not yet seen first.
 // A tap opens the story viewer; it plays every ring after it too.
 let {canPost=false}:{canPost?:boolean}=$props();
 let composing=$state(false);
 onMount(()=>{void loadStories()});
 let mine=$derived(stories.rings.find(r=>r.mine));
 let shown=$derived(stories.rings.filter(r=>r.stories.length));
 const open=(id:string)=>{const i=shown.findIndex(r=>r.id===id);if(i>=0)openStories(shown,i)};
</script>
{#if stories.loaded&&(canPost||shown.length)}
 <section class="mb-6 rounded-lg border px-3 py-3" aria-label="Stories">
  <div class="flex items-center justify-between px-1 pb-2"><h2 class="font-semibold">Stories</h2><a class="label hover:text-foreground hover:underline" href="/profile">Your profile</a></div>
  <ul class="flex gap-4 overflow-x-auto pb-1">
   {#if mine}<li class="relative grid w-18 shrink-0 justify-items-center gap-1 text-center">
    <button type="button" class="rounded-full" aria-label={mine.stories.length?'Your story':'Add to your story'} onclick={()=>mine.stories.length?open(mine.id):canPost&&(composing=true)}><Avatar name={mine.name} logo={mine.logo} size={64} ring={mine.stories.length?'seen':'none'}/></button>
    {#if canPost}<button type="button" class="absolute top-11 right-1 grid size-6 place-items-center rounded-full border-2 border-background bg-blue-600 text-white" aria-label="Add to your story" onclick={()=>composing=true}><Plus class="size-3.5"/></button>{/if}
    <span class="label w-full truncate">Your story</span>
   </li>{/if}
   {#each shown.filter(r=>!r.mine) as r (r.id)}<li class="grid w-18 shrink-0 justify-items-center gap-1 text-center">
    <button type="button" class="rounded-full" aria-label={`Stories of ${r.name}`} onclick={()=>open(r.id)}><Avatar name={r.name} logo={r.logo} size={64} ring={r.seen?'seen':'new'}/></button>
    <span class={['w-full truncate text-xs',r.seen?'text-muted-foreground':'font-medium']} translate="no">{r.name}</span>
   </li>{/each}
   {#if !shown.filter(r=>!r.mine).length}<li class="label self-center px-2">Stories from the businesses you follow, your customers and suppliers show here.</li>{/if}
  </ul>
 </section>
{/if}
{#if composing}<Composer kind="story" close={()=>composing=false} done={()=>{composing=false;void loadStories(true)}}/>{/if}
