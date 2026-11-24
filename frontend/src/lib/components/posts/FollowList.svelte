<script lang="ts">
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import BusinessRow from './BusinessRow.svelte';
 import { getFollows, removeFollower, type BusinessCard } from '$lib/posts.svelte';
 // A profile's followers or the businesses it follows. On one's own followers, Remove takes a business off them.
 let {tid,list,mine=false,canFollow=true,close}:{tid:string;list:'followers'|'following';mine?:boolean;canFollow?:boolean;close:()=>void}=$props();
 let rows=$state<BusinessCard[]|null>(null);let error=$state('');
 $effect(()=>{void getFollows(tid,list).then(r=>rows=r).catch(e=>error=(e as Error).message)});
 async function remove(card:BusinessCard){try{toast.success((await removeFollower(card.id)).message);rows=rows?.filter(r=>r.id!==card.id)??null}catch(e){toast.error((e as Error).message)}}
</script>
<Dialog.Root open onOpenChange={o=>{if(!o)close()}}>
 <Dialog.Content class="max-h-[85dvh] overflow-hidden sm:max-w-md">
  <Dialog.Header><Dialog.Title>{list==='followers'?'Followers':'Following'}</Dialog.Title></Dialog.Header>
  <div class="-mx-2 max-h-[65dvh] overflow-y-auto px-2">
   {#if error}<p class="text-destructive py-4 text-sm" role="alert">{error}</p>
   {:else if !rows}<p class="label py-6 text-center">Loading…</p>
   {:else}<ul class="divide-y">{#each rows as card (card.id)}
    <BusinessRow {card} {canFollow} go={close} remove={mine&&list==='followers'&&canFollow?()=>remove(card):undefined}/>
   {:else}<li class="label py-6 text-center">{list==='followers'?'No followers yet.':'Not following anyone yet.'}</li>{/each}</ul>{/if}
  </div>
 </Dialog.Content>
</Dialog.Root>
