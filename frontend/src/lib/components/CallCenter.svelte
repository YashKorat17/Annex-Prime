<script lang="ts">
 import { Phone, PhoneOff, Video } from '@lucide/svelte';
 import { phone, callAbout } from '$lib/phone.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import type { Call } from '$lib/types';
 import CallScreen from './CallScreen.svelte';
 // Always on while signed in: incoming calls ring at the top right of every page, and the call on screen covers the page.
 // A team call rings only the person called; a customer's call everyone whose role answers customers, until one answers.
 let {store}:{store:WorkspaceStore}=$props();
 $effect(()=>{phone.attach(store.user);store.onCall=c=>phone.hear(c);return()=>{store.onCall=null}});
 // What can be shown on camera: this metal's products, with an invite's own list first.
 let products=$derived(store.view.filter(r=>r.kind==='products'));
 const peerOf=(c:Call)=>phone.session?.side==='a'?c.to.name:c.from.name;
 const whoCalls=(c:Call)=>c.from.type==='visitor'?`Customer${c.from.phone?` · ${c.from.phone}`:''}`:'Your team';
</script>

{#if phone.session&&phone.call}{@const c=phone.call}
 <CallScreen session={phone.session} peer={peerOf(c)} about={callAbout(c)} catalogue={products} pinned={c.productIds??(c.productId?[c.productId]:[])} close={()=>phone.close()}/>
{/if}
{#if phone.incoming.length}
 <div class="fixed top-[calc(var(--header-h,3.5rem)+0.5rem)] right-3 z-[80] grid w-80 max-w-[calc(100vw-1.5rem)] gap-2" aria-live="assertive">
  {#each phone.incoming as c (c.id)}
   <div role="alertdialog" aria-label={`${c.video?'Video':'Voice'} call from ${c.from.name}`} class="grid gap-3 rounded-xl border bg-white p-3 shadow-xl">
    <div class="flex items-start gap-3">
     <span class="grid size-10 shrink-0 animate-pulse place-items-center rounded-full bg-black text-white">{#if c.video}<Video class="size-5"/>{:else}<Phone class="size-5"/>{/if}</span>
     <div class="min-w-0"><div class="label">{c.video?'Video':'Voice'} call · {whoCalls(c)}</div><div class="truncate font-semibold">{c.from.name}</div>{#if callAbout(c)}<div class="label line-clamp-2">{callAbout(c)}</div>{/if}</div>
    </div>
    {#if phone.session}<p class="label">Put down your call to answer this one.</p>{/if}
    <div class="flex gap-2">
     <button type="button" class="inline-flex flex-1 items-center justify-center gap-1.5 rounded-md border px-2 py-2 text-sm font-medium hover:bg-muted" onclick={()=>phone.decline(c)}><PhoneOff class="size-4"/>{c.from.type==='team'?'Decline':'Ignore'}</button>
     <button type="button" class="inline-flex flex-1 items-center justify-center gap-1.5 rounded-md border px-2 py-2 text-sm font-medium hover:bg-muted disabled:opacity-50" disabled={phone.busy||!!phone.session} onclick={()=>phone.answer(c,false)}><Phone class="size-4"/>Voice</button>
     <button type="button" class="inline-flex flex-1 items-center justify-center gap-1.5 rounded-md bg-black px-2 py-2 text-sm font-medium text-white hover:bg-black/85 disabled:opacity-50" disabled={phone.busy||!!phone.session} onclick={()=>phone.answer(c,true)} title={c.video?'Answer with your camera':'Answer and show your camera'}><Video class="size-4"/>Video</button>
    </div>
   </div>
  {/each}
 </div>
{/if}
