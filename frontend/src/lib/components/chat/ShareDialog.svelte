<script lang="ts">
 import { Search, Check } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { ScrollArea } from '$lib/components/ui/scroll-area';
 import { Badge } from '$lib/components/ui/badge';
 import BizAvatar from './BizAvatar.svelte';
 import { discover, type BusinessCard, type Post } from '$lib/posts.svelte';
 import { listChats, sendText } from '$lib/chat.svelte';
 // Send a post or reel to businesses, as Instagram's share sheet: the latest conversations first, or a search; up to ten at once,
 // with a message. Each gets it in its conversation; a reel sent on counts toward its ranking.
 let {post,close}:{post:Post;close:()=>void}=$props();
 let q=$state('');let people=$state<BusinessCard[]>([]);let recent=$state<BusinessCard[]>([]);let picked=$state<BusinessCard[]>([]);let note=$state('');let busy=$state(false);
 $effect(()=>{void listChats().then(c=>recent=c.map(x=>x.with).slice(0,20)).catch(()=>{})});
 let timer:ReturnType<typeof setTimeout>|undefined;
 $effect(()=>{const text=q.trim();clearTimeout(timer);if(!text){people=[];return}timer=setTimeout(()=>void discover(text).then(r=>people=r).catch(()=>{}),250);return()=>clearTimeout(timer)});
 let rows=$derived((q.trim()?people:recent).filter(c=>!c.mine));
 const toggle=(c:BusinessCard)=>{picked=picked.some(p=>p.id===c.id)?picked.filter(p=>p.id!==c.id):picked.length<10?[...picked,c]:picked};
 async function send(){if(!picked.length||busy)return;busy=true;let sent=0;
  for(const c of picked){try{await sendText(c.id,note.trim(),undefined,post.id);sent++}catch(e){toast.error(`${c.name}: ${(e as Error).message}`)}}
  busy=false;if(sent){toast.success(sent===1?`Sent to ${picked[0].name}`:`Sent to ${sent} businesses`);close()}}
</script>
<Dialog.Root open onOpenChange={o=>{if(!o&&!busy)close()}}>
 <Dialog.Content class="max-h-[88dvh] overflow-hidden sm:max-w-md">
  <Dialog.Header><Dialog.Title>Send {post.kind==='reel'?'reel':'post'}</Dialog.Title></Dialog.Header>
  <label class="relative block"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" bind:value={q} placeholder="Search businesses" aria-label="Search businesses"/></label>
  {#if picked.length}<div class="flex flex-wrap gap-1">{#each picked as c (c.id)}<Badge variant="secondary" translate="no">{c.name}</Badge>{/each}</div>{/if}
  <ScrollArea class="-mx-2 h-[45dvh] max-h-80 px-2"><ul>
   {#each rows as c (c.id)}{@const on=picked.some(p=>p.id===c.id)}<li><button type="button" class="flex w-full items-center gap-3 rounded-lg px-1.5 py-2 text-left hover:bg-muted" aria-pressed={on} onclick={()=>toggle(c)}>
    <BizAvatar name={c.name} logo={c.logo} size="lg"/><span class="min-w-0 flex-1 truncate font-medium" translate="no">{c.name}</span>
    <span class={['grid size-6 place-items-center rounded-full border-2',on?'border-sky-600 bg-sky-600 text-white':'border-muted-foreground/40']}>{#if on}<Check class="size-4"/>{/if}</span></button></li>
   {:else}<li class="label py-6 text-center text-sm">{q.trim()?'No business by that name.':'Search for a business to send it to.'}</li>{/each}
  </ul></ScrollArea>
  {#if picked.length}<div class="grid gap-2 border-t pt-3"><Input bind:value={note} maxlength={4000} placeholder="Write a message…" aria-label="Message"/><Button disabled={busy} onclick={send}>{busy?'Sending…':picked.length===1?'Send':`Send separately (${picked.length})`}</Button></div>{/if}
 </Dialog.Content>
</Dialog.Root>
