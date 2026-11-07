<script lang="ts">
 import { onMount } from 'svelte';
 import { Gem, Mail, MapPin, Phone, Radio, Video } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { pub } from '$lib/api';
 import { whenLabel, type CallJoin, type InvitePage } from '$lib/types';
 import Closed from './Closed.svelte';
 import VisitorCall from './VisitorCall.svelte';
 import { callsOn } from '$lib/site';
 // A live show invite: /live/<id>#<key>, sent by a business to one customer. It shows the pieces the business chose and a button
 // to call them; whoever in the business is in AnnexPrime answers and shows the pieces on camera. The key after # never reaches
 // a server's logs; the page sends it with each request.
 let {id}:{id:string}=$props();
 const key=location.hash.slice(1);
 let page=$state<InvitePage|null>(null);let closed=$state('');let calling=$state<boolean|null>(null);
 onMount(()=>{if(!callsOn){closed='Live shows are switched off for now.';return}if(!/^[0-9a-f]{32}$/.test(key)){closed='This invite link is incomplete. Open the whole link the business sent you.';return}
  pub<InvitePage>(`/calls/${id}?key=${key}`).then(r=>page=r.data).catch(e=>closed=(e as Error).message)});
 const image=(img:string)=>`/api/public/calls/${id}/images/${img}?key=${key}`;
 const start=async(who:{name:string;phone:string;video:boolean}):Promise<Omit<CallJoin,'side'>>=>(await pub<Omit<CallJoin,'side'>>(`/calls/${id}/ring`,'POST',{...who,key})).data;
 let place=$derived(page?[page.seller.city,page.seller.state].filter(Boolean).join(', '):'');
 const initials=(name:string)=>name.split(/\s+/).map(w=>w[0]).join('').slice(0,2).toUpperCase();
</script>

<svelte:head><title>{page?`Live show · ${page.seller.name}`:'Live show'}</title></svelte:head>
{#if closed}<Closed message={closed}/>
{:else if !page}<div class="grid min-h-dvh place-items-center"><span class="label">Loading…</span></div>
{:else}
 <div class="flex min-h-dvh flex-col bg-white">
  <header class="border-b"><div class="mx-auto flex max-w-5xl items-center gap-3 px-4 py-3"><span class="grid size-9 shrink-0 place-items-center rounded-md bg-black text-xs font-semibold text-white">{initials(page.seller.name)}</span><span class="min-w-0"><span class="block truncate font-semibold">{page.seller.name}</span>{#if place}<span class="label block truncate">{place}</span>{/if}</span></div></header>
  <main class="mx-auto grid w-full max-w-5xl flex-1 content-start gap-6 p-4 md:p-6">
   <section class="grid gap-4 rounded-2xl bg-black p-6 text-white md:grid-cols-[minmax(0,1fr)_auto] md:items-center md:p-8">
    <div class="grid gap-1"><p class="inline-flex items-center gap-1.5 text-sm text-white/70"><Radio class="size-4"/>Live show</p><h1 class="text-2xl font-semibold tracking-tight md:text-3xl">Hello {page.name}</h1>
     <p class="text-white/80">{page.by} from {page.seller.name} invites you to a live {page.video?'video':'voice'} call to see {page.products.length?`${page.products.length} piece${page.products.length===1?'':'s'} chosen for you`:'their jewellery'}.</p>
     {#if page.note}<p class="mt-1 whitespace-pre-wrap text-white/90">“{page.note}”</p>{/if}
     <p class="mt-1 text-sm text-white/60">This page is open until {whenLabel(page.expiresAt)}.</p></div>
    <div class="flex flex-wrap gap-2"><Button size="lg" variant="secondary" onclick={()=>calling=true}><Video data-icon="inline-start"/>Video call</Button><Button size="lg" variant="outline" class="border-white/40 bg-transparent text-white hover:bg-white/10 hover:text-white" onclick={()=>calling=false}><Phone data-icon="inline-start"/>Voice call</Button></div>
   </section>
   {#if page.products.length}<section class="grid gap-3"><h2 class="font-semibold">Pieces to see</h2><p class="label">On the call, tap the bag button to ask to see one of these.</p>
    <ul class="grid grid-cols-2 gap-3 md:grid-cols-4">{#each page.products as p (p.id)}<li class="overflow-hidden rounded-lg border">
     <span class="grid aspect-square place-items-center bg-muted">{#if p.images?.length}<img src={image(p.images[0])} alt={p.name} loading="lazy" class="size-full object-cover"/>{:else}<Gem class="text-muted-foreground size-8"/>{/if}</span>
     <span class="grid gap-0.5 p-3"><span class="font-medium break-words">{p.name}</span>{#if p.code||p.purity}<span class="label">{[p.code,p.purity].filter(Boolean).join(' · ')}</span>{/if}</span>
    </li>{/each}</ul>
   </section>{/if}
  </main>
  <footer class="border-t bg-muted/40"><div class="mx-auto flex max-w-5xl flex-wrap items-center gap-x-6 gap-y-2 px-4 py-4 text-sm text-muted-foreground">
   {#if page.seller.phone}<a href={`tel:${page.seller.phone}`} class="inline-flex items-center gap-1.5 hover:text-black"><Phone class="size-3.5"/>{page.seller.phone}</a>{/if}
   {#if page.seller.email}<a href={`mailto:${page.seller.email}`} class="inline-flex items-center gap-1.5 break-all hover:text-black"><Mail class="size-3.5"/>{page.seller.email}</a>{/if}
   {#if place}<span class="inline-flex items-center gap-1.5"><MapPin class="size-3.5"/>{place}</span>{/if}
   <span class="ml-auto text-xs">Powered by AnnexPrime</span>
  </div></footer>
 </div>
 {#if calling!==null}<VisitorCall seller={page.seller.name} video={calling} about={`Live show with ${page.by}`} name={page.name} phone={page.phone??''} askable={page.products.map(p=>({id:p.id,name:p.name,image:p.images?.length?image(p.images[0]):undefined}))} {start} close={()=>calling=null}/>{/if}
{/if}
