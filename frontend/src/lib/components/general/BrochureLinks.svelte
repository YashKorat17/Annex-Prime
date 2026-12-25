<script lang="ts">
 import { onDestroy, untrack } from 'svelte';
 import { Copy, ExternalLink, Link2, Pencil, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { api, type Reply } from '$lib/api';
 import { brochureUrl, type BrochureBody, type BrochureLink } from '$lib/brochurepicks';
 import { whenLabel } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // The PDF Maker's dynamic links (brochures.rs): pages anyone with the address opens, showing all the PDF shows. The products' own
 // changes show there by themselves. A brochure with a link stays joined to it (linkId, on this device): what is changed here is
 // saved to the link a moment later, until the brochure is let go of. body is the brochure as it is now; onopen puts a link's
 // brochure on the page, to change it; undrawn: CAD pictures drawn on this page alone, which the link does not have.
 let {store,body,linkId=$bindable(''),token=$bindable(''),undrawn=0,onopen}:{store:WorkspaceStore;body:BrochureBody;linkId?:string;token?:string;undrawn?:number;onopen:(l:BrochureLink)=>void}=$props();
 let links=$state.raw<BrochureLink[]>([]);let ready=$state(false);let making=$state(false);let saving=$state(false);let failed=$state('');let removing=$state('');let deleting=$state(false);
 let joined=$derived(links.find(l=>l.id===linkId));let others=$derived(links.filter(l=>l.id!==linkId));
 // The joined link's address goes on the PDF as well.
 $effect(()=>{token=joined?.token??''});
 const nameOf=(l:BrochureLink)=>l.look.title||'Product brochure';
 async function load(){try{links=(await api<Reply<BrochureLink[]>>('/brochures')).data??[];if(linkId&&!links.some(l=>l.id===linkId))linkId='';ready=true}catch{/* the next change of the links asks again */}}
 $effect(()=>{void store.changes.brochures;untrack(()=>void load())});
 // What the joined link holds, as last sent. A link just joined holds the brochure as it is, so only what changes from then on goes.
 let of='',sent='',now='';
 $effect(()=>{const id=linkId;now=JSON.stringify(body);if(!id){of='';return}if(id!==of){of=id;sent=now;return}if(now===sent||!body.picks.length)return;const t=setTimeout(()=>void push(id,now),1500);return()=>clearTimeout(t)});
 // Leaving the page before the moment is over still saves it.
 onDestroy(()=>{if(of&&now!==sent&&(JSON.parse(now) as BrochureBody).picks.length)void push(of,now)});
 async function push(id:string,text:string){
  saving=true;
  try{const r=(await api<Reply<BrochureLink>>(`/brochures/${id}`,'PATCH',JSON.parse(text))).data;if(of===id)sent=text;links=links.map(l=>l.id===id?r:l);failed=''}
  catch(e){failed=(e as Error).message;if((e as {status?:number}).status===404)void load()}finally{saving=false}
 }
 async function make(){
  making=true;const text=JSON.stringify(body);
  try{const r=(await api<Reply<BrochureLink>>('/brochures','POST',JSON.parse(text))).data;links=[r,...links];of=r.id;sent=text;linkId=r.id;failed='';await copy(r,'The link is ready and copied')}
  catch(e){toast.error((e as Error).message)}finally{making=false}
 }
 async function copy(l:BrochureLink,say='Link copied'){try{await navigator.clipboard.writeText(brochureUrl(l.token));toast.success(say)}catch{toast.info(brochureUrl(l.token))}}
 async function drop(l:BrochureLink){deleting=true;try{const r=await api<Reply>(`/brochures/${l.id}`,'DELETE');if(linkId===l.id)linkId='';links=links.filter(x=>x.id!==l.id);removing='';toast.success(r.message)}catch(e){toast.error((e as Error).message)}finally{deleting=false}}
</script>

{#snippet ask(l:BrochureLink)}{#if removing===l.id}<div class="flex w-full flex-wrap items-center gap-2 border-t pt-2 text-sm"><p class="w-full">Delete this link? Whoever has it sees nothing any more. The products stay as they are.</p><Button size="sm" variant="destructive" disabled={deleting} onclick={()=>void drop(l)}>{deleting?'Deleting…':'Delete'}</Button><Button size="sm" variant="ghost" onclick={()=>removing=''}>Keep</Button></div>{/if}{/snippet}

<section class="grid min-w-0 gap-3 rounded-lg border bg-white p-4">
 <div><h3 class="font-semibold">Dynamic link</h3><p class="label text-sm">A page with everything this PDF shows, to send instead of the file or along with it. New photos, rates, stock and names show on it by themselves.</p></div>
 {#if joined}
  <div class="grid gap-2 rounded-md border p-2.5">
   <div class="flex min-w-0 gap-2"><Input class="min-w-0 flex-1" readonly aria-label="The link" value={brochureUrl(joined.token)} onfocus={e=>(e.currentTarget as HTMLInputElement).select()}/><Button aria-label="Copy the link" onclick={()=>void copy(joined!)}><Copy data-icon="inline-start"/>Copy</Button></div>
   <div class="flex flex-wrap items-center gap-2"><Button size="sm" variant="outline" href={brochureUrl(joined.token)} target="_blank" rel="noopener"><ExternalLink data-icon="inline-start"/>Open</Button><Button size="sm" variant="ghost" onclick={()=>linkId=''}>Stop changing it</Button><Button size="sm" variant="ghost" onclick={()=>removing=joined!.id}><Trash2 data-icon="inline-start"/>Delete</Button><span class="label ml-auto text-xs" role="status">{saving?'Saving…':failed?'':'Up to date'}</span></div>
   {#if failed}<p class="text-sm text-destructive">{failed} <Button variant="link" size="sm" class="h-auto p-0" onclick={()=>void push(joined!.id,JSON.stringify(body))}>Try again</Button></p>{/if}
   <p class="label text-xs">What you change in this brochure changes on the link too. Press Stop changing it, or Clear, to start another brochure; the link stays as it is.</p>
   {@render ask(joined)}
  </div>
 {:else}<Button class="justify-self-start" disabled={making||!ready||!body.picks.length} onclick={()=>void make()}><Link2 data-icon="inline-start"/>{making?'Making…':'Make a link'}</Button>{/if}
 {#if undrawn}<p class="text-sm text-amber-700">{undrawn===1?'1 CAD picture was':`${undrawn} CAD pictures were`} drawn on this page alone. Keep them as the designs’ pictures to have them on the link.</p>{/if}
 {#if others.length}<ul class="grid gap-1.5">{#each others as l (l.id)}<li class="flex flex-wrap items-center gap-2 rounded-md border p-2"><div class="min-w-0 flex-1"><span class="block truncate text-sm font-medium" translate="no">{nameOf(l)}</span><span class="label block truncate text-xs">{l.picks.length} {l.picks.length===1?'item':'items'} · changed {whenLabel(l.updatedAt)}</span></div>
  <div class="flex shrink-0"><Button size="icon-sm" variant="ghost" aria-label={`Copy the link of ${nameOf(l)}`} title="Copy the link" onclick={()=>void copy(l)}><Copy/></Button><Button size="icon-sm" variant="ghost" href={brochureUrl(l.token)} target="_blank" rel="noopener" aria-label={`Open ${nameOf(l)}`} title="Open the page"><ExternalLink/></Button><Button size="icon-sm" variant="ghost" aria-label={`Change ${nameOf(l)}`} title="Change what it shows" onclick={()=>onopen(l)}><Pencil/></Button><Button size="icon-sm" variant="ghost" aria-label={`Delete the link of ${nameOf(l)}`} title="Delete the link" onclick={()=>removing=l.id}><Trash2/></Button></div>
  {@render ask(l)}</li>{/each}</ul>{/if}
</section>
