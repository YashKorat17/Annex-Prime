<script lang="ts">
 import type { Snippet } from 'svelte';
 import { LifeBuoy, Mail, MapPin, Phone, Search, ShoppingBag } from '@lucide/svelte';
 import { Input } from '$lib/components/ui/input';
 import { route, go } from '$lib/router.svelte';
 import type { LinkPage } from '$lib/types';
 import LanguageSwitch from '../LanguageSwitch.svelte';
 // Every link's page, built like the business's own small website: its name, the banner its owner set, and how to reach them and
 // customer care. A shopping link also gets the shop's menu, a search box and the order button; base is where its pages start
 // (Shop) and count is the items in the order.
 let {token,page,children,base='',banner=true,count=0,query=$bindable('')}:{token:string;page:LinkPage;children:Snippet;base?:string;banner?:boolean;count?:number;query?:string}=$props();
 let place=$derived([page.seller.city,page.seller.state].filter(Boolean).join(', '));
 let hasBanner=$derived(banner&&!!(page.bannerImage||page.bannerTitle||page.bannerText));
 let shop=$derived(page.type==='shop');
 let home=$derived(base||'/');
 let nav=$derived([[home,'Shop'],[`${base}/about`,'About us'],[`${base}/contact`,'Contact us'],[`${base}/orders`,'My orders']]);
 const here=(href:string)=>href===home?route.path===home||route.path.startsWith(`${base}/p/`):route.path===href;
 const initials=(name:string)=>name.split(/\s+/).map(w=>w[0]).join('').slice(0,2).toUpperCase();
 // Searching from another page of the shop goes back to the products.
 const typed=()=>{if(route.path!==home)go(home)};
</script>

<svelte:head><title>{page.name} · {page.seller.name}</title></svelte:head>
<div class="flex min-h-dvh flex-col bg-white">
 <header class="sticky top-0 z-30 border-b bg-white/95 backdrop-blur">
  <div class="mx-auto flex max-w-6xl items-center gap-3 px-4 py-3">
   <a href={shop?home:undefined} class="flex min-w-0 items-center gap-3">
    <span class="grid size-9 shrink-0 place-items-center rounded-md bg-black text-xs font-semibold text-white">{initials(page.seller.name)}</span>
    <span class="min-w-0"><span class="block truncate font-semibold" translate="no">{page.seller.name}</span>{#if place}<span class="label block truncate" translate="no">{place}</span>{/if}</span>
   </a>
   <LanguageSwitch class={shop?'order-last':'ml-auto'}/>
   {#if shop}
    <form role="search" class="relative ml-auto hidden w-full max-w-sm md:block" onsubmit={e=>{e.preventDefault();typed()}}><Search class="text-muted-foreground pointer-events-none absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" aria-label="Search products" placeholder="Search products…" bind:value={query} oninput={typed}/></form>
    <a href={`${base}/cart`} class="ml-auto inline-flex shrink-0 items-center gap-2 rounded-md bg-black px-3 py-2 text-sm font-medium text-white hover:bg-black/85 md:ml-0" aria-label={`${page.kind==='retail'?'Your cart':'Your order'}, ${count} ${page.kind==='retail'?'piece':'item'}${count===1?'':'s'}`}><ShoppingBag class="size-4"/><span class="hidden sm:inline">{page.kind==='retail'?'Your cart':'Your order'}</span>{#if count}<span class="grid min-w-5 place-items-center rounded-full bg-white px-1 text-xs font-semibold text-black tabular-nums">{count}</span>{/if}</a>
   {/if}
  </div>
  {#if shop}<nav class="no-scrollbar mx-auto flex max-w-6xl gap-1 overflow-x-auto px-4 pb-2" aria-label="Shop">
   {#each nav as [href,label] (href)}<a {href} aria-current={here(href)?'page':undefined} class={['shrink-0 rounded-md px-3 py-1.5 text-sm font-medium',here(href)?'bg-muted text-black':'text-muted-foreground hover:bg-muted hover:text-black']}>{label}</a>{/each}
  </nav>{/if}
 </header>
 {#if hasBanner}<section class="relative overflow-hidden bg-black text-white" aria-label="Banner">
  {#if page.bannerImage}<img src={`/api/public/links/${token}/images/${page.bannerImage}`} alt="" class="absolute inset-0 size-full object-cover"/>{/if}
  <div class={['relative mx-auto flex max-w-6xl flex-col justify-end gap-1 px-4 py-8 md:py-14',page.bannerImage&&'min-h-52 bg-linear-to-t from-black/70 to-transparent md:min-h-72']}>
   {#if page.bannerTitle}<h1 class="text-2xl font-semibold tracking-tight md:text-4xl">{page.bannerTitle}</h1>{/if}
   {#if page.bannerText}<p class="max-w-2xl whitespace-pre-wrap text-sm md:text-base">{page.bannerText}</p>{/if}
  </div>
 </section>{/if}
 <main class="mx-auto w-full max-w-6xl flex-1 p-4 md:p-6">{@render children()}</main>
 <footer class="border-t bg-muted/40">
  <div class="mx-auto grid max-w-6xl gap-8 px-4 py-8 text-sm sm:grid-cols-2 lg:grid-cols-4">
   <div class="grid content-start gap-2 lg:col-span-2">
    <div class="font-semibold">{page.seller.name}</div>
    <p class="label">{[page.seller.businessType,place].filter(Boolean).join(' · ')}</p>
    {#if page.about||page.bannerText}<p class="text-muted-foreground line-clamp-3 max-w-md">{page.about||page.bannerText}</p>{/if}
   </div>
   {#if shop}<div class="grid content-start gap-2"><div class="font-medium">Shop</div>{#each nav as [href,label] (href)}<a {href} class="text-muted-foreground hover:text-black">{label}</a>{/each}</div>{/if}
   <div class="grid content-start gap-2"><div class="font-medium">Contact</div>
    {#if page.seller.phone}<a href={`tel:${page.seller.phone}`} class="text-muted-foreground inline-flex items-center gap-2 hover:text-black"><Phone class="size-3.5"/>{page.seller.phone}</a>{/if}
    {#if page.seller.email}<a href={`mailto:${page.seller.email}`} class="text-muted-foreground inline-flex items-center gap-2 break-all hover:text-black"><Mail class="size-3.5 shrink-0"/>{page.seller.email}</a>{/if}
    {#if place}<span class="text-muted-foreground inline-flex items-center gap-2"><MapPin class="size-3.5"/>{place}</span>{/if}
    <a href={`/help?link=${token}`} class="inline-flex items-center gap-2 font-medium hover:underline"><LifeBuoy class="size-3.5"/>Customer care</a>
   </div>
  </div>
  <div class="border-t"><div class="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-x-6 gap-y-1 px-4 py-4 text-xs text-muted-foreground"><span>© {new Date().getFullYear()} {page.seller.name}{page.seller.gstin?` · GSTIN ${page.seller.gstin}`:''}</span><span>Powered by AnnexOne</span></div></div>
 </footer>
</div>
