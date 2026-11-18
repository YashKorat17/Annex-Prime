<script lang="ts">
 import { Check, ShoppingBag, Store, Tag } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { go } from '$lib/router.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // The first time someone comes in, two questions before the app: do they buy, sell or both on the AnnexOne Shop, and which categories they
 // need now. The answers stay on their account (the API's intro); the shop opens on those categories. "Later" asks again next visit.
 let {store}:{store:WorkspaceStore}=$props();
 const later='annexprime-intro-later';
 let skipped=$state(false);
 try{skipped=sessionStorage.getItem(later)==='1'}catch{/* no storage */}
 let open=$derived(!!store.user&&!store.user.intro&&!store.access?.suspended&&!skipped);
 const sides=[['buyer','Buyer','I buy from other businesses',ShoppingBag],['seller','Seller','I sell my products',Tag],['both','Both','I buy and I sell',Store]] as const;
 let step=$state(1);let side=$state<'buyer'|'seller'|'both'|''>('');let picked=$state<string[]>([]);let find=$state('');let busy=$state(false);
 let listed=$derived(store.categories.filter(c=>c.toLowerCase().includes(find.trim().toLowerCase())));
 const toggle=(c:string)=>picked=picked.includes(c)?picked.filter(x=>x!==c):[...picked,c];
 function skip(){skipped=true;try{sessionStorage.setItem(later,'1')}catch{/* asks again on the next load */}}
 async function save(){if(!side)return;busy=true;try{const r=await store.saveIntro(side,picked);toast.success(r.message);if(side!=='seller'&&picked.length)go('/shop')}catch(e){toast.error((e as Error).message)}finally{busy=false}}
</script>

<Dialog.Root {open} onOpenChange={o=>{if(!o)skip()}}>
 <Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg">
  <Dialog.Header><Dialog.Title>{step===1?'Welcome to AnnexOne':'What do you need now?'}</Dialog.Title>
   <Dialog.Description>{step===1?'Two quick questions, so AnnexOne opens on what matters to you.':side==='seller'?'Pick the categories you sell.':'Pick the categories you are looking for. The shop shows them first.'}</Dialog.Description></Dialog.Header>
  {#if step===1}
   <div class="grid gap-2" role="radiogroup" aria-label="What type of user are you">
    <p class="text-sm font-medium">What type of user are you?</p>
    {#each sides as [value,label,hint,Icon] (value)}<button type="button" role="radio" aria-checked={side===value} class={['flex items-center gap-3 rounded-lg border p-3 text-left transition hover:bg-muted',side===value&&'border-black ring-1 ring-black']} onclick={()=>side=value}>
     <span class="grid size-9 shrink-0 place-items-center rounded-md bg-muted"><Icon class="size-4"/></span><span class="min-w-0 flex-1"><span class="block font-medium">{label}</span><span class="label text-xs">{hint}</span></span>{#if side===value}<Check class="size-4"/>{/if}</button>{/each}
   </div>
   <div class="flex justify-between gap-2"><Button variant="ghost" onclick={skip}>Later</Button><Button disabled={!side} onclick={()=>step=2}>Next</Button></div>
  {:else}
   <div class="grid gap-2">
    {#if store.categories.length>8}<Input aria-label="Find a category" placeholder="Find a category…" bind:value={find}/>{/if}
    <div class="flex max-h-72 flex-wrap gap-1.5 overflow-y-auto">{#each listed as c (c)}<button type="button" aria-pressed={picked.includes(c)} class={['inline-flex items-center gap-1 rounded-full border px-3 py-1 text-sm transition',picked.includes(c)?'border-black bg-black text-white':'hover:bg-muted']} onclick={()=>toggle(c)}>{#if picked.includes(c)}<Check class="size-3.5"/>{/if}{c}</button>
     {:else}<p class="label">{store.categories.length?'No category matches.':'No categories yet. You can skip this step.'}</p>{/each}</div>
    <p class="label text-xs">{picked.length?`${picked.length} chosen`:'Choose any, or none.'}</p>
   </div>
   <div class="flex justify-between gap-2"><Button variant="ghost" onclick={()=>step=1}>Back</Button><Button disabled={busy} onclick={save}>{busy?'Saving…':'Done'}</Button></div>
  {/if}
 </Dialog.Content>
</Dialog.Root>
