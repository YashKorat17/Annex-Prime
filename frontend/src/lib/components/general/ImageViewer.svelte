<script lang="ts">
 // A product's photos full screen over any page (imageview.svelte.ts opens it). Left and right arrows, the buttons or a swipe
 // go through them; a click on the photo shows it at its own size (and back); Escape or the cross closes it.
 import { Dialog as DialogPrimitive } from 'bits-ui';
 import { ChevronLeft, ChevronRight, ExternalLink, X, ZoomIn, ZoomOut } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { imageView } from '$lib/imageview.svelte';
 import { imageSrc } from '$lib/types';
 import { backCloses } from '$lib/backcloses';

 let v=$derived(imageView.current);
 let src=$derived(v?imageSrc(v.images[v.at]):'');
 let zoomed=$state(false);
 let startX=0;
 $effect(()=>{void v?.at;zoomed=false});
 const key=(e:KeyboardEvent)=>{if(e.key==='ArrowLeft'){e.preventDefault();imageView.step(-1)}else if(e.key==='ArrowRight'){e.preventDefault();imageView.step(1)}};
 const down=(e:PointerEvent)=>{if(e.pointerType!=='mouse')startX=e.clientX};
 const up=(e:PointerEvent)=>{if(e.pointerType==='mouse'||zoomed)return;const dx=e.clientX-startX;if(Math.abs(dx)>50)imageView.step(dx<0?1:-1)};
</script>

<DialogPrimitive.Root open={!!v} onOpenChange={o=>{if(!o)imageView.close()}}>
 <DialogPrimitive.Portal>
  <DialogPrimitive.Overlay class="data-open:animate-in data-closed:animate-out data-closed:fade-out-0 data-open:fade-in-0 fixed inset-0 z-50 bg-black/95 duration-150"/>
  <DialogPrimitive.Content class="fixed inset-0 z-50 grid grid-rows-[auto_minmax(0,1fr)_auto] text-white outline-none" onkeydown={key} {@attach backCloses}>
   {#if v}
    <header class="flex items-center gap-2 px-3 pt-[calc(0.5rem+var(--safe-top,0px))] pb-2 sm:px-4">
     <div class="min-w-0 flex-1">
      <DialogPrimitive.Title class="truncate font-semibold">{v.title||'Photo'}</DialogPrimitive.Title>
      <DialogPrimitive.Description class="text-xs text-white/70">{v.images.length>1?`Photo ${v.at+1} of ${v.images.length}`:'Photo'}{v.images.length>1?' · arrows or swipe for the others':''}</DialogPrimitive.Description>
     </div>
     <Button variant="ghost" size="icon" class="text-white hover:bg-white/15 hover:text-white" aria-label={zoomed?'Fit to the screen':'Show at full size'} title={zoomed?'Fit to the screen':'Show at full size'} onclick={()=>zoomed=!zoomed}>{#if zoomed}<ZoomOut/>{:else}<ZoomIn/>{/if}</Button>
     <Button variant="ghost" size="icon" class="text-white hover:bg-white/15 hover:text-white" href={src} target="_blank" rel="noopener" aria-label="Open the photo in a new tab" title="Open in a new tab"><ExternalLink/></Button>
     <DialogPrimitive.Close class="grid size-9 place-items-center rounded-md hover:bg-white/15" aria-label="Close"><X class="size-5"/></DialogPrimitive.Close>
    </header>
    <div class="relative min-h-0">
     <!-- svelte-ignore a11y_no_static_element_interactions -->
     <!-- Absolutely placed, so the photo's box has a definite height and the whole photo fits inside it. -->
     <div class={['absolute inset-0',zoomed?'overflow-auto':'overflow-hidden p-2 sm:p-4']} onpointerdown={down} onpointerup={up}>
      {#key src}<button type="button" class={['block',zoomed?'cursor-zoom-out':'size-full cursor-zoom-in']} aria-label={zoomed?'Fit to the screen':'Show at full size'} onclick={()=>zoomed=!zoomed}>
       <img {src} alt={`${v.title||'Photo'} ${v.at+1}`} draggable="false" class={zoomed?'max-w-none':'size-full object-contain select-none'}/>
      </button>{/key}
     </div>
     {#if v.images.length>1}
      <Button variant="secondary" size="icon" class="absolute top-1/2 left-2 -translate-y-1/2 rounded-full bg-white/90 text-black shadow sm:left-4" aria-label="Previous photo" onclick={()=>imageView.step(-1)}><ChevronLeft/></Button>
      <Button variant="secondary" size="icon" class="absolute top-1/2 right-2 -translate-y-1/2 rounded-full bg-white/90 text-black shadow sm:right-4" aria-label="Next photo" onclick={()=>imageView.step(1)}><ChevronRight/></Button>
     {/if}
    </div>
    {#if v.images.length>1}
     <div class="no-scrollbar flex justify-center-safe gap-2 overflow-x-auto px-3 pt-2 pb-[calc(0.75rem+var(--safe-bottom,0px))]" role="group" aria-label="All photos">
      {#each v.images as image,i (image+i)}<button type="button" class={['size-14 shrink-0 overflow-hidden rounded-md border-2',i===v.at?'border-white':'border-transparent opacity-60 hover:opacity-100']} aria-label={`Photo ${i+1}`} aria-current={i===v.at||undefined} onclick={()=>imageView.go(i)}><img src={imageSrc(image,true)} alt="" loading="lazy" class="size-full object-cover"/></button>{/each}
     </div>
    {:else}<div class="pb-[var(--safe-bottom,0px)]"></div>{/if}
   {/if}
  </DialogPrimitive.Content>
 </DialogPrimitive.Portal>
</DialogPrimitive.Root>
