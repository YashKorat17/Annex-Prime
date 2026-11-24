<script lang="ts">
 import { Search } from '@lucide/svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Input } from '$lib/components/ui/input';
 import BusinessRow from './BusinessRow.svelte';
 import { discover, type BusinessCard } from '$lib/posts.svelte';
 // Find businesses to follow: a search by name or city, and without one, suggestions (backend follows.go discover): those that
 // follow this business and wait for a follow back, its customers and suppliers, then businesses of its state, most followed first.
 let {close,canFollow=true}:{close:()=>void;canFollow?:boolean}=$props();
 let q=$state('');let rows=$state<BusinessCard[]>([]);let busy=$state(true);let error=$state('');
 let timer:ReturnType<typeof setTimeout>|undefined;let asked=0;
 async function find(text:string){const mine=++asked;busy=true;error='';try{const r=await discover(text.trim());if(mine===asked)rows=r}catch(e){if(mine===asked)error=(e as Error).message}finally{if(mine===asked)busy=false}}
 $effect(()=>{const text=q;clearTimeout(timer);timer=setTimeout(()=>void find(text),text?250:0);return()=>clearTimeout(timer)});
</script>
<Dialog.Root open onOpenChange={o=>{if(!o)close()}}>
 <Dialog.Content class="max-h-[88dvh] overflow-hidden sm:max-w-md">
  <Dialog.Header><Dialog.Title>Find businesses</Dialog.Title><Dialog.Description>Follow businesses on AnnexOne to see their reels, posts and stories.</Dialog.Description></Dialog.Header>
  <label class="relative block"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" bind:value={q} placeholder="Search by name or city" aria-label="Search businesses"/></label>
  <div class="-mx-2 max-h-[55dvh] overflow-y-auto px-2">
   {#if !q&&!busy&&rows.length}<p class="label pt-1 text-xs font-medium tracking-wide uppercase">Suggested for you</p>{/if}
   {#if error}<p class="text-destructive py-4 text-sm" role="alert">{error}</p>
   {:else if busy&&!rows.length}<p class="label py-6 text-center">Looking…</p>
   {:else}<ul class="divide-y">{#each rows as card (card.id)}<BusinessRow {card} {canFollow} go={close}/>{:else}<li class="label py-6 text-center">{q?'No business by that name.':'No suggestions yet. Search for a business by its name.'}</li>{/each}</ul>{/if}
  </div>
 </Dialog.Content>
</Dialog.Root>
