<script lang="ts">
 import { Flame, Gem, Plus, Star, TrendingUp } from '@lucide/svelte';
 import { money, type ShopProduct } from '$lib/types';
 // One product on a shop's pages: its photo, name, price and stars, with a badge for the shop's top trending and top selling
 // products. big is a large tile of the Trending now grid, its photo filling the tile with the words over it. add, on a retail
 // product with one price, puts a piece in the cart from the card.
 let {p,href,src,retail,price,from=false,big=false,add}:{p:ShopProduct;href:string;src:(id:string,small?:boolean)=>string;retail:boolean;price:number;from?:boolean;big?:boolean;add?:()=>void}=$props();
 const stars=(tenths:number)=>(tenths/10).toFixed(1).replace(/\.0$/,'');
 let badge=$derived(p.trending&&p.trending<=3?{icon:Flame,text:p.trending===1?'#1 Trending':'Trending'}:p.selling&&p.selling<=3?{icon:TrendingUp,text:p.selling===1?'#1 Best seller':'Best seller'}:null);
 let out=$derived(p.available===false);
</script>

{#snippet photo()}
 <a {href} class="block size-full outline-none" tabindex="-1" aria-hidden="true">
  {#if p.images?.length}<img src={src(p.images[0],!big)} alt="" loading="lazy" decoding="async" class="size-full object-cover transition-transform duration-500 group-hover:scale-105"/>
  {:else}<span class="grid size-full place-items-center bg-muted"><Gem class={['text-muted-foreground',big?'size-12':'size-8']}/></span>{/if}
 </a>
 {#if badge||out}<span class="pointer-events-none absolute top-2 left-2 z-10 flex flex-wrap gap-1">
  {#if badge}{@const Icon=badge.icon}<span class="inline-flex items-center gap-1 rounded-full bg-black/85 px-2 py-0.5 text-[11px] font-medium text-white"><Icon class="size-3"/>{badge.text}</span>{/if}
  {#if out}<span class="rounded-full bg-white/90 px-2 py-0.5 text-[11px] font-medium text-destructive">{retail?'Out of stock':'Made to order'}</span>{/if}
 </span>{/if}
 {#if add&&!out}<button type="button" class={['absolute right-2 z-10 grid size-9 place-items-center rounded-full bg-white text-black shadow-md ring-1 ring-black/10 transition hover:scale-105 hover:bg-black hover:text-white active:scale-95',big?'top-2':'bottom-2']} aria-label={`Add ${p.name} to cart`} onclick={add}><Plus class="size-4"/></button>{/if}
{/snippet}

{#snippet words()}
 <span class={['font-medium break-words',big?'line-clamp-2 text-base leading-snug md:text-xl':'line-clamp-2']}>{p.name}</span>
 {#if !big&&(p.code||p.purity)}<span class="label truncate">{[p.code,p.purity].filter(Boolean).join(' · ')}</span>{/if}
 {#if retail}{#if price}<span class="font-semibold tabular-nums">{from?'From ':''}{money(price)}</span>{:else}<span class={big?'text-sm text-white/80':'label'}>Price on request</span>{/if}
 {:else if p.saleRatePaise}<span class="tabular-nums">{money(p.saleRatePaise)} / g</span>{/if}
 {#if p.comments}<span class={['inline-flex items-center gap-1 text-xs',big?'text-white/80':'text-muted-foreground']}>{#if p.stars}<Star class="size-3 fill-current"/>{stars(p.stars)} · {/if}{p.comments} review{p.comments===1?'':'s'}</span>{/if}
{/snippet}

{#if big}
 <article class="group relative h-full overflow-hidden rounded-2xl border bg-muted transition duration-300 hover:shadow-xl focus-within:ring-3 focus-within:ring-ring/30">
  <div class="absolute inset-0">{@render photo()}</div>
  <a {href} class="absolute inset-x-0 bottom-0 grid gap-0.5 bg-linear-to-t from-black/85 via-black/45 to-transparent p-3 pt-12 text-white md:p-4 md:pt-20 outline-none">{@render words()}</a>
 </article>
{:else}
 <article class="group grid h-full content-start overflow-hidden rounded-xl border bg-white transition duration-300 hover:-translate-y-0.5 hover:shadow-lg focus-within:ring-3 focus-within:ring-ring/30">
  <div class="relative aspect-square overflow-hidden bg-muted">{@render photo()}</div>
  <a {href} class="grid gap-0.5 p-3 outline-none">{@render words()}</a>
 </article>
{/if}
