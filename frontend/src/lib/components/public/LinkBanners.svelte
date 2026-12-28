<script lang="ts">
 import { ChevronLeft, ChevronRight, Pause, Play } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import * as Carousel from '$lib/components/ui/carousel';
 import type { CarouselAPI } from '$lib/components/ui/carousel/context';
 import { soft } from '$lib/flight';
 import { still, toHead, toPage, type LinkBanner, type LinkShown } from '$lib/linkpage';
 // The top of a link's page: its title, large, and its banners in a row that is pulled along with a finger or moves on by
 // itself, the next one looking in from the side. The dot of the banner on show fills while it shows; a hand on the banners,
 // the pause button or the banners out of sight holds it. For whoever asked for less motion nothing moves by itself.
 let {data,photo}:{data:LinkShown;photo:(id:string,small?:boolean)=>string}=$props();
 let banners=$derived(data.banners??[]);
 let row=$state.raw<CarouselAPI|undefined>();let now=$state(0);
 // The time of a banner runs once its picture is there to be looked at (or is known not to come).
 let seen=$state<Record<string,boolean>>({});let waits=$derived(!!banners[now]?.image&&!seen[banners[now].image]);
 const photoIn=(id:string)=>(img:HTMLImageElement)=>{const off=soft(img);if(img.complete)seen[id]=true;return off};
 let hand=$state(false);let away=$state(false);let paused=$state(still());
 $effect(()=>{const r=row;if(!r)return;const on=()=>now=r.selectedScrollSnap();r.on('select',on).on('reInit',on);return()=>{r.off('select',on).off('reInit',on)}});
 const show=(i:number)=>row?.scrollTo((i+banners.length)%banners.length,still());
 const href=(b:LinkBanner)=>b.to==='products'?'#products':b.to.startsWith('page:')?toPage(b.to.slice(5)):b.to.startsWith('in:')?toHead(b.to.slice(3)):'';
 // A banner with words is tall on a phone, so they fit on it; one that is a picture alone keeps the shape it was made in.
 let worded=$derived(banners.some(b=>b.title||b.text||b.button));
 const watched=(node:HTMLElement)=>{const io=new IntersectionObserver(e=>{away=!e[0].isIntersecting},{threshold:0.35});io.observe(node);return()=>io.disconnect()};
</script>

<div class={['lk-leave mx-auto w-full max-w-5xl px-5 text-center text-balance',data.cover?'pt-12 pb-9 sm:pt-20 sm:pb-12':'pt-8 pb-6 sm:pt-12 sm:pb-8']} translate="no">
 <h1 class={['font-semibold tracking-[-0.035em] wrap-break-word',data.cover?'text-[2.75rem] leading-[1.04] sm:text-7xl lg:text-[5.25rem]':'text-3xl sm:text-5xl']}>{#each data.title.split(/\s+/) as word,i (i)}<span class="lk-come inline-block" style:--n={i}>{word}</span>{' '}{/each}</h1>
 {#if data.subtitle}<p class="lk-come mx-auto mt-4 max-w-[34em] text-lg leading-snug text-muted-foreground sm:mt-6 sm:text-2xl sm:leading-snug" style:--n={data.title.split(/\s+/).length+1}>{data.subtitle}</p>{/if}
</div>

{#if banners.length}
 <!-- svelte-ignore a11y_no_static_element_interactions -->
 <div class="lk-settle lk-band" data-held={hand||paused||away||waits||undefined} {@attach watched} onpointerenter={e=>{if(e.pointerType==='mouse')hand=true}} onpointerleave={()=>hand=false} onfocusin={()=>hand=true} onfocusout={()=>hand=false}>
  <Carousel.Root opts={{align:'center',containScroll:false,loop:banners.length>2,duration:34}} setApi={a=>row=a} aria-label="Banners">
   <Carousel.Content class={banners.length>1?'-ms-3 sm:-ms-5':'mx-auto max-w-7xl ms-auto px-4 sm:px-6'}>
    {#each banners as b,i (i)}{const to=$derived(href(b))}
     <Carousel.Item class={banners.length>1?'basis-[90%] ps-3 sm:basis-[84%] sm:ps-5 xl:basis-[min(72rem,80%)]':'ps-0'} inert={i!==now}>
      <div class={['relative isolate flex overflow-hidden rounded-[1.25rem] bg-muted transition-[scale,opacity] duration-700 ease-(--sheet) sm:rounded-[1.75rem]',worded?'aspect-4/5 sm:aspect-video sm:max-h-[66dvh]':'aspect-video max-h-[80dvh]',b.image&&'[--color-black:#000] [--color-white:#fff]','w-full',i!==now&&'scale-[0.965] opacity-60']}>
       {#if b.image}<img src={photo(b.image)} alt={b.title} fetchpriority={i===0?'high':'low'} loading={i<2?'eager':'lazy'} decoding="async" draggable="false" onload={()=>seen[b.image]=true} onerror={e=>{seen[b.image]=true;(e.currentTarget as HTMLElement).style.visibility='hidden'}} {@attach photoIn(b.image)} class={['absolute inset-0 -z-10 size-full object-cover',worded&&'lk-drift']}/>{#if b.title||b.text||b.button}<span class={['absolute inset-0 -z-10 bg-linear-to-t from-black/70 via-black/15 to-transparent transition-opacity duration-500',!seen[b.image]&&'opacity-0']}></span>{/if}{/if}
       <!-- Its words are white, so they come with the picture they stand on. -->
       <div class={['grid w-full justify-items-start gap-3 self-end p-6 transition-opacity duration-500 sm:gap-4 sm:p-12',b.image&&!seen[b.image]&&'opacity-0',b.image?'text-white':'text-foreground']} translate="no">
        {#if b.title}<h2 class="max-w-[14em] text-3xl leading-[1.08] font-semibold tracking-[-0.03em] text-balance sm:text-5xl lg:text-6xl">{b.title}</h2>{/if}
        {#if b.text}<p class={['max-w-[32em] text-base leading-snug sm:text-xl sm:leading-snug',b.image?'text-white/85':'text-muted-foreground']}>{b.text}</p>{/if}
        {#if b.button&&to}<Button href={to} size="lg" class="mt-1 h-11 rounded-full px-6 text-base transition active:scale-95">{b.button}</Button>{/if}
       </div>
      </div>
     </Carousel.Item>
    {/each}
   </Carousel.Content>
  </Carousel.Root>
  {#if banners.length>1}
   <div class="mt-5 flex items-center justify-center gap-3" onanimationend={e=>{if(e.animationName==='lk-time')show(now+1)}}>
    <Button variant="secondary" size="icon-lg" class="hidden rounded-full sm:inline-flex" aria-label="Previous banner" onclick={()=>show(now-1)}><ChevronLeft/></Button>
    <div class="flex h-12 items-center gap-1 rounded-full bg-muted px-4">
     {#each banners as _,i (i)}<button type="button" class="grid h-12 place-items-center px-1" aria-label={`Banner ${i+1} of ${banners.length}`} aria-current={i===now||undefined} onclick={()=>show(i)}><span class="lk-dot block h-2 overflow-hidden rounded-full bg-foreground/25" data-now={i===now||undefined}><span class="block h-full rounded-full bg-foreground"></span></span></button>{/each}
    </div>
    <Button variant="secondary" size="icon-lg" class="size-12 rounded-full" aria-label={paused?'Play the banners':'Pause the banners'} onclick={()=>paused=!paused}>{#if paused}<Play/>{:else}<Pause/>{/if}</Button>
    <Button variant="secondary" size="icon-lg" class="hidden rounded-full sm:inline-flex" aria-label="Next banner" onclick={()=>show(now+1)}><ChevronRight/></Button>
   </div>
  {/if}
 </div>
{/if}
