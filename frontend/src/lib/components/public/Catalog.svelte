<script lang="ts">
 import { onMount } from 'svelte';
 import { BookImage, ChevronLeft, ChevronRight, Mail, MapPin, Phone } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import * as Dialog from '$lib/components/ui/dialog';
 import { api, type Reply } from '$lib/api';
 import type { BrochureStyle } from '$lib/brochure';
 import { printAccents, type PrintAccent } from '$lib/types';
 // A brochure of the PDF Maker as a page (/catalog/<token>): what its PDF shows, as the products and designs are now. The server works
 // out every line from the records (brochures.rs), so a new photo, rate or stock shows here by itself; the page asks again every half
 // minute while it is looked at, and when the visitor comes back to it.
 interface Item { id: string; title: string; section: string; notes: string; photos: string[]; facts: [string, string][] }
 interface Shown { title: string; subtitle: string; style: BrochureStyle; accent: PrintAccent; cover: boolean; fill: boolean; by: string; business: { name: string; logo: string; phone?: string; email?: string; place?: string }; items: Item[] }
 let {token}:{token:string}=$props();
 let data=$state.raw<Shown|null>(null);let error=$state('');let big=$state.raw<{item:Item;at:number}|null>(null);
 let had='';
 async function load(){
  try{const r=(await api<Reply<Shown>>(`/public/brochures/${encodeURIComponent(token)}`)).data,text=JSON.stringify(r);error='';if(text!==had){had=text;data=r;document.title=`${r.title} · ${r.business.name}`}}
  // A moment without internet leaves what is shown; a link that ended closes the page.
  catch(e){if(!data||(e as {status?:number}).status===404){data=null;had='';error=(e as Error).message}}
 }
 onMount(()=>{void load();const look=()=>{if(!document.hidden)void load()};const t=setInterval(look,30_000);document.addEventListener('visibilitychange',look);return()=>{clearInterval(t);document.removeEventListener('visibilitychange',look)}});
 const photo=(id:string,small=false)=>`/api/public/brochures/${encodeURIComponent(token)}/media/${encodeURIComponent(id)}${small?'?size=thumb':''}`;
 let colour=$derived(`rgb(${(printAccents[data?.accent??'']??printAccents['']).rgb.join(' ')})`);
 // Under their headings as the PDF has them: by range the ranges in order, with what has none at the end.
 const last=(s:string)=>s==='CAD designs'?2:s==='Other products'?1:0;
 let groups=$derived.by(()=>{const m=new Map<string,Item[]>();for(const x of data?.items??[]){const g=m.get(x.section);if(g)g.push(x);else m.set(x.section,[x])}const all=[...m];return data?.by==='range'?all.sort((a,b)=>last(a[0])-last(b[0])||a[0].localeCompare(b[0],undefined,{numeric:true})):all});
 let labels=$derived([...new Set((data?.items??[]).flatMap(x=>x.facts.map(f=>f[0])))]);
 const initials=(name:string)=>name.split(/\s+/).map(v=>v[0]??'').join('').slice(0,2).toUpperCase();
 const turn=(by:number)=>{if(big)big={item:big.item,at:(big.at+by+big.item.photos.length)%big.item.photos.length}};
</script>

{#snippet picture(x:Item,css:string,sizes:string)}
 {#if x.photos.length}<button type="button" class={['block w-full cursor-zoom-in overflow-hidden bg-white',css]} aria-label={`See the photos of ${x.title}`} onclick={()=>big={item:x,at:0}}><img src={photo(x.photos[0],true)} srcset={`${photo(x.photos[0],true)} 480w, ${photo(x.photos[0])} 1600w`} {sizes} alt={x.title} loading="lazy" decoding="async" class={['size-full',data?.fill&&!x.photos[0].startsWith('file-')?'object-cover':'object-contain']}/></button>
 {:else}<span class={['grid w-full place-items-center bg-muted text-3xl font-semibold text-muted-foreground/60',css]}>{initials(x.title)}</span>{/if}
{/snippet}

{#snippet more(x:Item)}{#if x.photos.length>1}<div class="flex gap-1.5">{#each x.photos.slice(1) as p,i (p)}<button type="button" class="size-12 cursor-zoom-in overflow-hidden rounded border bg-white" aria-label={`Photo ${i+2} of ${x.title}`} onclick={()=>big={item:x,at:i+1}}><img src={photo(p,true)} alt="" loading="lazy" decoding="async" class="size-full object-cover"/></button>{/each}</div>{/if}{/snippet}

{#snippet facts(rows:[string,string][])}{#if rows.length}<dl class="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-0.5 text-sm">{#each rows as [label,value],i (i)}<dt class="text-muted-foreground">{label}</dt><dd class="break-words whitespace-pre-line tabular-nums">{value}</dd>{/each}</dl>{/if}{/snippet}

<div class="mx-auto grid min-h-dvh w-full max-w-6xl content-start gap-6 p-4 sm:p-8" style:--accent-of={colour}>
 {#if error}
  <div class="grid justify-items-center gap-2 self-center rounded-lg border p-10 text-center"><BookImage class="size-8 text-muted-foreground"/><p class="font-medium">{error}</p><p class="label">Ask the business for a new one.</p></div>
 {:else if !data}
  <Skeleton class="h-28 rounded-lg"/><div class="grid grid-cols-2 gap-4 md:grid-cols-3 lg:grid-cols-4" aria-label="Loading…">{#each {length:8} as _,i (i)}<Skeleton class="aspect-[3/4] rounded-lg"/>{/each}</div>
 {:else}
  <header class={['grid gap-4 rounded-lg p-5 sm:p-8',data.cover?'text-white':'border-b-2']} style:background={data.cover?colour:undefined} style:border-color={data.cover?undefined:colour} translate="no">
   <div class="flex min-w-0 items-center gap-3">{#if data.business.logo}<img src={photo(data.business.logo,true)} alt="" class="h-12 max-w-32 rounded bg-white object-contain p-1"/>{/if}<span class="min-w-0 font-medium break-words">{data.business.name}</span></div>
   <div><h1 class="text-2xl font-semibold break-words sm:text-4xl">{data.title}</h1>{#if data.subtitle}<p class="mt-1 text-base opacity-90 sm:text-lg">{data.subtitle}</p>{/if}</div>
   {#if data.business.phone||data.business.email||data.business.place}<div class="flex flex-wrap gap-x-5 gap-y-1.5 text-sm">
    {#if data.business.phone}<a class="inline-flex items-center gap-1.5 hover:underline" href={`tel:${data.business.phone.replace(/[^\d+]/g,'')}`}><Phone class="size-4"/>{data.business.phone}</a>{/if}
    {#if data.business.email}<a class="inline-flex min-w-0 items-center gap-1.5 break-all hover:underline" href={`mailto:${data.business.email}`}><Mail class="size-4 shrink-0"/>{data.business.email}</a>{/if}
    {#if data.business.place}<span class="inline-flex items-center gap-1.5"><MapPin class="size-4"/>{data.business.place}</span>{/if}
   </div>{/if}
  </header>
  {#each groups as [head,list] (head)}<section class="grid gap-3" translate="no">
   {#if head}<h2 class="flex items-baseline justify-between gap-3 border-l-4 pl-3 text-lg font-semibold" style:border-color={colour}><span class="min-w-0 break-words">{head}</span><span class="label text-sm font-normal tabular-nums">{list.length}</span></h2>{/if}
   {#if data.style==='table'}
    <div class="hidden overflow-x-auto rounded-lg border md:block"><table class="w-full text-left text-sm"><thead class="text-white" style:background={colour}><tr><th class="w-20 p-2"></th><th class="p-2">Name</th>{#each labels as l (l)}<th class="p-2">{l}</th>{/each}</tr></thead><tbody>
     {#each list as x (x.id)}{const say=$derived(new Map(x.facts))}<tr class="border-t"><td class="p-2">{@render picture(x,'size-16 rounded','64px')}</td><td class="p-2 font-medium">{x.title}{#if x.notes}<span class="label block font-normal whitespace-pre-line">{x.notes}</span>{/if}</td>{#each labels as l (l)}<td class="p-2 whitespace-pre-line tabular-nums">{say.get(l)??''}</td>{/each}</tr>{/each}
    </tbody></table></div>
    <ul class="grid gap-3 md:hidden">{#each list as x (x.id)}<li class="grid grid-cols-[4.5rem_minmax(0,1fr)] gap-3 rounded-lg border p-2.5">{@render picture(x,'size-18 rounded','72px')}<div class="grid content-start gap-1"><h3 class="font-medium break-words">{x.title}</h3>{@render facts(x.facts)}{#if x.notes}<p class="label text-sm whitespace-pre-line">{x.notes}</p>{/if}</div></li>{/each}</ul>
   {:else if data.style==='list'}
    <ul class="grid gap-3 lg:grid-cols-2">{#each list as x (x.id)}<li class="grid gap-3 rounded-lg border p-3 sm:grid-cols-[12rem_minmax(0,1fr)]"><div class="grid content-start gap-1.5">{@render picture(x,'aspect-square rounded-md','(min-width: 640px) 192px, 90vw')}{@render more(x)}</div><div class="grid content-start gap-2"><h3 class="font-semibold break-words">{x.title}</h3>{@render facts(x.facts)}{#if x.notes}<p class="label text-sm whitespace-pre-line">{x.notes}</p>{/if}</div></li>{/each}</ul>
   {:else}
    <ul class={['grid gap-4',data.style==='photos'?'grid-cols-2 md:grid-cols-3 lg:grid-cols-4':'sm:grid-cols-2 lg:grid-cols-3']}>{#each list as x (x.id)}<li class="grid content-start overflow-hidden rounded-lg border">{@render picture(x,'aspect-square','(min-width: 1024px) 360px, (min-width: 640px) 45vw, 95vw')}
     <div class="grid gap-2 p-3">{@render more(x)}<h3 class="font-semibold break-words">{x.title}</h3>{@render facts(data.style==='photos'?x.facts.filter(f=>f[0]==='Code'):x.facts)}{#if x.notes&&data.style!=='photos'}<p class="label text-sm whitespace-pre-line">{x.notes}</p>{/if}</div></li>{/each}</ul>
   {/if}
  </section>{:else}<p class="label rounded-lg border px-3 py-16 text-center">Nothing to show right now.</p>{/each}
  <p class="label pb-4 text-center text-xs">This page is always up to date.</p>
 {/if}
</div>

<Dialog.Root open={!!big} onOpenChange={o=>{if(!o)big=null}}><Dialog.Content class="max-h-[95vh] overflow-y-auto sm:max-w-3xl">
 {#if big}<Dialog.Header><Dialog.Title translate="no">{big.item.title}</Dialog.Title><Dialog.Description class="sr-only">Photo {big.at+1} of {big.item.photos.length}</Dialog.Description></Dialog.Header>
  <img src={photo(big.item.photos[big.at])} alt={big.item.title} class="mx-auto max-h-[75vh] w-full rounded-md bg-white object-contain"/>
  {#if big.item.photos.length>1}<div class="flex items-center justify-center gap-3"><Button variant="outline" size="icon" aria-label="Previous photo" onclick={()=>turn(-1)}><ChevronLeft/></Button><span class="label tabular-nums">{big.at+1} / {big.item.photos.length}</span><Button variant="outline" size="icon" aria-label="Next photo" onclick={()=>turn(1)}><ChevronRight/></Button></div>{/if}{/if}
</Dialog.Content></Dialog.Root>
