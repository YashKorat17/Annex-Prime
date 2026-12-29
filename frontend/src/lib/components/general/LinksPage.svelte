<script lang="ts">
 import { untrack } from 'svelte';
 import { Copy, CopyPlus, Ellipsis, ExternalLink, Globe, MessageCircle, Pencil, Plus, Power, RefreshCw, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as AlertDialog from '$lib/components/ui/alert-dialog';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
 import * as Empty from '$lib/components/ui/empty';
 import * as InputGroup from '$lib/components/ui/input-group';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import { api, type Reply } from '$lib/api';
 import { brochureUrl, linkName, type BrochureLink, type LinkRow } from '$lib/brochurepicks';
 import { go, goBack, route } from '$lib/router.svelte';
 import { heldFor } from '$lib/held';
 import { whenLabel } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import LinkEditor, { unsaved } from './LinkEditor.svelte';
 // Links (/links, brochures.rs): pages of the business's products for its customers, as many as it needs, each with its own products,
 // banners and pages. Anyone with a link's address opens it, so each can be closed for a while, given a new address, or deleted.
 // ?link=<id> (or new) opens one to change (LinkEditor.svelte), so Back returns to the list.
 let {store,writable}:{store:WorkspaceStore;writable:boolean}=$props();
 const held=untrack(()=>heldFor(store)),last=held.get<LinkRow[]>('links');
 let rows=$state.raw<LinkRow[]>(last??[]);let ready=$state(!!last);let failed=$state('');
 $effect(()=>{if(ready)held.set('links',rows)});
 async function load(){try{rows=(await api<Reply<LinkRow[]>>('/brochures')).data??[];failed=''}catch(e){failed=(e as Error).message}finally{ready=true}}
 $effect(()=>{void store.changes.brochures;untrack(()=>void load())});
 let at=$derived(writable?route.query.get('link')??'':'');
 // The one just made keeps its editor open, now under its own address.
 function saved(l:LinkRow,fresh:boolean){rows=fresh?[l,...rows.filter(x=>x.id!==l.id)]:rows.map(x=>x.id===l.id?l:x);if(fresh)go(`/links?link=${l.id}`,true)}
 async function copy(l:LinkRow){try{await navigator.clipboard.writeText(brochureUrl(l.token));toast.success('Link copied')}catch{toast.info(brochureUrl(l.token))}}
 let busy=$state('');
 async function run<T>(l:LinkRow,call:()=>Promise<T>){busy=l.id;try{return await call()}catch(e){toast.error((e as Error).message);if((e as {status?:number}).status===404)void load();return undefined}finally{busy=''}}
 async function change(l:LinkRow,body:{off?:boolean;renew?:boolean}){const r=await run(l,()=>api<Reply<LinkRow>>(`/brochures/${l.id}/state`,'POST',body));if(!r)return;rows=rows.map(x=>x.id===l.id?r.data:x);toast.success(r.message)}
 async function remove(l:LinkRow){const r=await run(l,()=>api<Reply>(`/brochures/${l.id}`,'DELETE'));if(!r)return;rows=rows.filter(x=>x.id!==l.id);toast.success(r.message)}
 // A second link like this one, with an address of its own.
 async function again(l:LinkRow){
  const r=await run(l,async()=>{const {picks,auto,look,show,by,site}=(await api<Reply<BrochureLink>>(`/brochures/${l.id}`)).data;return api<Reply<LinkRow>>('/brochures','POST',{name:`${linkName(l)} (copy)`.slice(0,60),picks,auto,look,show,by,site})});
  if(!r)return;rows=[r.data,...rows.filter(x=>x.id!==r.data.id)];toast.success('Copied. Change it to suit.');go(`/links?link=${r.data.id}`);
 }
 // What waits for a yes: both take the page away from whoever has the address now.
 let asking=$state.raw<{l:LinkRow;what:'delete'|'renew'}|null>(null);
 const holds=(l:LinkRow)=>l.auto?(l.items?`Products come by themselves, ${l.items} chosen`:'Products come by themselves'):l.items===1?'1 chosen':`${l.items} chosen`;
</script>

{#if at}{#key at}<LinkEditor {store} id={at} onsaved={saved}/>{/key}
{:else}
 <div class="grid gap-4">
  <div class="flex flex-wrap items-center gap-3"><div class="min-w-0 flex-1"><h2 class="text-2xl font-semibold tracking-tight">Links</h2><p class="label text-sm">Web pages of your products to send to customers. New photos, rates and stock show on them by themselves.</p></div>{#if writable&&rows.length}<Button href="/links?link=new"><Plus data-icon="inline-start"/>New link</Button>{/if}</div>
  {#if !ready}<div class="grid gap-3 lg:grid-cols-2">{#each [0,1] as i (i)}<Skeleton class="h-40 rounded-xl"/>{/each}</div>
  {:else if failed&&!rows.length}<div class="grid justify-items-center gap-2 rounded-2xl border border-dashed px-3 py-10 text-center"><p>{failed}</p><Button size="sm" variant="outline" onclick={()=>void load()}>Try again</Button></div>
  {:else if !rows.length}
   <Empty.Root class="border bg-white"><Empty.Header><Empty.Media variant="icon"><Globe/></Empty.Media><Empty.Title>No links yet</Empty.Title><Empty.Description>A link is a page with your products, banners, a search and pages such as About us. Send it on WhatsApp; customers need no app and no sign-in.</Empty.Description></Empty.Header>{#if writable}<Empty.Content><Button href="/links?link=new"><Plus data-icon="inline-start"/>Make your first link</Button></Empty.Content>{/if}</Empty.Root>
  {:else}
   <ul class="grid gap-3 lg:grid-cols-2">{#each rows as l (l.id)}{const url=$derived(brochureUrl(l.token))}<li class="grid content-start gap-3 rounded-xl border bg-white p-4" aria-busy={busy===l.id}>
     <div class="flex items-start gap-3"><span class={['grid size-10 shrink-0 place-items-center rounded-lg',l.off?'bg-muted text-muted-foreground':'bg-black text-white']}><Globe class="size-5"/></span>
      <div class="min-w-0 flex-1"><div class="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1"><h3 class="min-w-0 truncate font-semibold" translate="no">{linkName(l)}</h3>{#if l.off}<Badge variant="secondary">Closed</Badge>{/if}{#if writable&&unsaved(store.company.id,l.id)}<Badge variant="outline">Changes not saved</Badge>{/if}</div><p class="label text-sm">{holds(l)}</p><p class="label truncate text-xs">Changed {whenLabel(l.updatedAt)}</p></div>
      {#if writable}<DropdownMenu.Root><DropdownMenu.Trigger>{#snippet child({props})}<Button {...props} variant="ghost" size="icon-sm" aria-label={`More for ${linkName(l)}`} disabled={busy===l.id}><Ellipsis/></Button>{/snippet}</DropdownMenu.Trigger><DropdownMenu.Content align="end" class="w-60">
        <DropdownMenu.Item onSelect={()=>void again(l)}><CopyPlus/>Make another like it</DropdownMenu.Item>
        <DropdownMenu.Item onSelect={()=>void change(l,{off:!l.off})}><Power/>{l.off?'Open the page again':'Close the page for now'}</DropdownMenu.Item>
        <DropdownMenu.Item onSelect={()=>asking={l,what:'renew'}}><RefreshCw/>Give it a new address</DropdownMenu.Item>
        <DropdownMenu.Separator/><DropdownMenu.Item variant="destructive" onSelect={()=>asking={l,what:'delete'}}><Trash2/>Delete</DropdownMenu.Item>
       </DropdownMenu.Content></DropdownMenu.Root>{/if}</div>
     <InputGroup.Root><InputGroup.Input readonly value={url} aria-label="The link" onfocus={e=>(e.currentTarget as HTMLInputElement).select()}/><InputGroup.Addon align="inline-end"><InputGroup.Button size="xs" onclick={()=>void copy(l)}><Copy/>Copy</InputGroup.Button></InputGroup.Addon></InputGroup.Root>
     <div class="flex flex-wrap gap-2">{#if writable}<Button size="sm" href={`/links?link=${l.id}`}><Pencil data-icon="inline-start"/>Change</Button>{/if}<Button size="sm" variant="outline" href={url} target="_blank" rel="noopener"><ExternalLink data-icon="inline-start"/>Open</Button><Button size="sm" variant="outline" href={`https://wa.me/?text=${encodeURIComponent(url)}`} target="_blank" rel="noopener noreferrer"><MessageCircle data-icon="inline-start"/>Send on WhatsApp</Button></div>
    </li>{/each}</ul>
  {/if}
 </div>
{/if}

<AlertDialog.Root open={!!asking} onOpenChange={o=>{if(!o)asking=null}}><AlertDialog.Content>
 <AlertDialog.Header><AlertDialog.Title>{asking?.what==='delete'?'Delete this link?':'Give this link a new address?'}</AlertDialog.Title><AlertDialog.Description>{asking?.what==='delete'?'Whoever has it sees nothing any more. Your products stay as they are.':'Whoever has the address it has now sees nothing any more. Send the new one to those who should.'}</AlertDialog.Description></AlertDialog.Header>
 <AlertDialog.Footer><AlertDialog.Cancel>Keep it</AlertDialog.Cancel><AlertDialog.Action variant={asking?.what==='delete'?'destructive':'default'} onclick={()=>{const x=asking;asking=null;if(x)void(x.what==='delete'?remove(x.l):change(x.l,{renew:true}))}}>{asking?.what==='delete'?'Delete':'New address'}</AlertDialog.Action></AlertDialog.Footer>
</AlertDialog.Content></AlertDialog.Root>
