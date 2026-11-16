<script lang="ts">
 import { onMount, untrack } from 'svelte';
 import { Inbox } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import * as Dialog from '$lib/components/ui/dialog';
 import { go } from '$lib/router.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { hasFeature, type Notice } from '$lib/types';
 // The header's notifications: invoices from other companies on AnnexPrime, companies a seller must confirm, orders from links, customer reports and
 // works past their due dates (workdue.go). New ones also show a message.
 let {store}:{store:WorkspaceStore}=$props();
 let open=$state(false);
 let unread=$derived(store.notices.filter(n=>!n.read).length);
 const when=(at:string)=>new Intl.DateTimeFormat('en-IN',{day:'2-digit',month:'short',hour:'2-digit',minute:'2-digit'}).format(new Date(at));
 // Undefined until the first check, so opening the app does not announce what already waited.
 let seen:string[]|undefined;
 // A live update brings a notification at once (and read marks from other devices); the minute's check covers a stream that was down.
 async function check(){try{await store.loadNotices();const fresh=seen?store.notices.filter(n=>!n.read&&!seen!.includes(n.id)):[];seen=store.notices.map(n=>n.id);
  if(fresh.length){toast.info(fresh.length===1?fresh[0].text:`${fresh.length} new notifications`,{action:{label:'Open',onClick:()=>open=true}});if(hasFeature('aes'))await store.loadAes()}}catch{/* the next check catches up */}}
 $effect(()=>{void store.changes.notices;void store.changes.all;untrack(()=>void check())});
 onMount(()=>{const timer=setInterval(check,60000);return()=>clearInterval(timer)});
 async function follow(n:Notice){open=false;go(n.link);if(!n.read)await store.readNotices(n.id).catch(e=>toast.error((e as Error).message))}
</script>
<Button variant="outline" size="icon" class="relative" aria-label={unread?`${unread} unread notifications`:'Notifications'} title="Notifications" onclick={()=>open=true}><Inbox/>{#if unread}<span class="bg-destructive absolute -top-1.5 -right-1.5 rounded-full px-1.5 text-xs font-semibold text-white tabular-nums">{unread}</span>{/if}</Button>
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg"><Dialog.Header><Dialog.Title>Notifications</Dialog.Title><Dialog.Description>Invoices from other businesses on AnnexPrime, orders from your links, customer reports and works not back by their due dates.</Dialog.Description></Dialog.Header>
 <ul class="grid gap-1">{#each store.notices as n (n.id)}<li><button class={['flex w-full items-start justify-between gap-3 rounded-md px-2 py-2 text-left hover:bg-muted',!n.read&&'font-medium']} onclick={()=>follow(n)}><span class="min-w-0 break-words">{n.text}</span><span class="label shrink-0 font-normal">{when(n.at)}</span></button></li>{:else}<li class="label">Nothing yet.</li>{/each}</ul>
 {#if unread}<div class="flex justify-end"><Button variant="outline" size="sm" onclick={()=>store.readNotices().catch(e=>toast.error((e as Error).message))}>Mark all read</Button></div>{/if}
</Dialog.Content></Dialog.Root>
