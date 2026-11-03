<script lang="ts">
 import type { Snippet } from 'svelte';
 import { LifeBuoy, Mail, MapPin, Phone } from '@lucide/svelte';
 import type { LinkPage } from '$lib/types';
 // Every link's page: the business, the banner its owner set, and how to reach them and customer care.
 let {token,page,children}:{token:string;page:LinkPage;children:Snippet}=$props();
 let place=$derived([page.seller.city,page.seller.state].filter(Boolean).join(', '));
 let hasBanner=$derived(!!(page.bannerImage||page.bannerTitle||page.bannerText));
</script>

<svelte:head><title>{page.name} · {page.seller.name}</title></svelte:head>
<div class="flex min-h-dvh flex-col bg-white">
 <header class="border-b px-4 py-3">
  <div class="mx-auto flex max-w-5xl items-center gap-3">
   <span class="grid size-9 shrink-0 place-items-center rounded-md bg-black text-xs font-semibold text-white">{page.seller.name.split(/\s+/).map(w=>w[0]).join('').slice(0,2).toUpperCase()}</span>
   <div class="min-w-0"><div class="truncate font-semibold">{page.seller.name}</div>{#if place}<div class="label truncate">{place}</div>{/if}</div>
  </div>
 </header>
 {#if hasBanner}<section class="relative overflow-hidden bg-black text-white" aria-label="Banner">
  {#if page.bannerImage}<img src={`/api/public/links/${token}/images/${page.bannerImage}`} alt="" class="absolute inset-0 size-full object-cover"/>{/if}
  <div class={['relative mx-auto flex max-w-5xl flex-col justify-end gap-1 px-4 py-8 md:py-14',page.bannerImage&&'min-h-52 bg-linear-to-t from-black/70 to-transparent md:min-h-72']}>
   {#if page.bannerTitle}<h1 class="text-2xl font-semibold tracking-tight md:text-4xl">{page.bannerTitle}</h1>{/if}
   {#if page.bannerText}<p class="max-w-2xl whitespace-pre-wrap text-sm md:text-base">{page.bannerText}</p>{/if}
  </div>
 </section>{/if}
 <main class="mx-auto w-full max-w-5xl flex-1 p-4 md:p-6">{@render children()}</main>
 <footer class="border-t bg-muted/40 px-4 py-5">
  <div class="mx-auto flex max-w-5xl flex-wrap items-center justify-between gap-x-6 gap-y-2 text-xs text-muted-foreground">
   <div class="flex flex-wrap items-center gap-x-4 gap-y-1">
    {#if page.seller.phone}<a href={`tel:${page.seller.phone}`} class="inline-flex items-center gap-1.5 hover:text-black"><Phone class="size-3.5"/>{page.seller.phone}</a>{/if}
    {#if page.seller.email}<a href={`mailto:${page.seller.email}`} class="inline-flex items-center gap-1.5 hover:text-black"><Mail class="size-3.5"/>{page.seller.email}</a>{/if}
    {#if place}<span class="inline-flex items-center gap-1.5"><MapPin class="size-3.5"/>{place}</span>{/if}
    {#if page.seller.gstin}<span>GSTIN {page.seller.gstin}</span>{/if}
   </div>
   <div class="flex items-center gap-4"><a href={`/help?link=${token}`} class="inline-flex items-center gap-1.5 font-medium text-black hover:underline"><LifeBuoy class="size-3.5"/>Customer care</a><span>Powered by AnnexPrime</span></div>
  </div>
 </footer>
</div>
