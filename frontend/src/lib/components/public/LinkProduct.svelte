<script lang="ts">
 import { tick, untrack } from 'svelte';
 import { Check, ChevronLeft, ChevronRight, MessageCircle, Phone, Share2, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import * as Carousel from '$lib/components/ui/carousel';
 import type { CarouselAPI } from '$lib/components/ui/carousel/context';
 import * as Dialog from '$lib/components/ui/dialog';
 import { pull } from '$lib/flight';
 import { codeOf, headOf, initials, still, type LinkItem } from '$lib/linkpage';
 // One product on a link, up close: its photos, everything the link says of it, and how to ask about it. Its photos are pulled
 // along with a finger, and a press brings one near. It has an address of its own, so it can be sent to someone, and Back closes
 // it. x is undefined while none is open; the panel stays mounted, so it is there the moment one is. Its photo comes out of the product's card and goes back into it (Catalog.svelte move): while it
 // travels (flying) the panel shows none. On a phone the panel is pulled down to close it.
 let {x,place,count,photo,url,business,whatsapp,phone,flying,close,turn}:{x:LinkItem|undefined;place:number;count:number;photo:(id:string,small?:boolean)=>string;url:string;business:string;whatsapp:string;phone:string;flying:boolean;close:()=>void;turn:(by:number)=>void}=$props();
 // What was open stays on the panel while it goes away.
 let item=$state.raw<LinkItem|undefined>();
 $effect.pre(()=>{if(x&&x!==item){if(x.id!==item?.id){n=0;near='';copied=false;lost=[]}item=x}});
 // The photo's side of the panel takes the first photo's own shape (its width by its height), so the photo fills it from edge to
 // edge (v2.13): one shape for every photo left bare strips beside a tall one. The shape is known from the product's card, whose
 // small copy is here already; opened by its address, from that copy as soon as it comes.
 let shapes=$state<Record<string,number>>({});
 $effect.pre(()=>{
  const id=item?.photos[0];if(!item||!id||untrack(()=>shapes[id]))return;
  const read=(img:HTMLImageElement)=>{if(img.naturalWidth&&img.naturalHeight)shapes[id]=img.naturalWidth/img.naturalHeight};
  const card=[...document.querySelectorAll<HTMLImageElement>(`[data-photo="${CSS.escape(item.id)}"] img`)].find(img=>img.naturalWidth);
  if(card){read(card);return}
  const small=new Image();small.onload=()=>read(small);small.src=photo(id,true);
 });
 // Never so narrow or so wide that nothing is left for the words beside it, or for a finger to press.
 let shape=$derived(Math.min(1.6,Math.max(0.6,shapes[item?.photos[0]??'']??0.86)));
 // Where the screen has no room for that shape, and beside the product's other photos, the photo shows once more behind itself, large
 // and out of focus (link.css lk-rest), so no part of the frame is bare. A photo cut out of its background gets none: what is around
 // it is the frame's own colour already, and the copy would show through it.
 let rest=$state<Record<string,boolean>>({});
 function behindIt(e:Event,id:string){
  let whole=true;
  try{const c=document.createElement('canvas');c.width=c.height=8;const g=c.getContext('2d');if(g){g.drawImage(e.currentTarget as HTMLImageElement,0,0,8,8);const d=g.getImageData(0,0,8,8).data;whole=[0,7,56,63].every(i=>d[i*4+3]>200)}}catch{/* a browser that keeps the picture's points to itself: it is taken for a whole one */}
  rest[id]=whole;
 }
 // Which way the next product comes in from: the side of the button, key or arrow that asked for it.
 let side=$state(0);
 const step=(by:number)=>{side=by;turn(by)};
 $effect(()=>{if(!x)side=0});
 // Photos of which neither copy loads.
 let lost=$state<string[]>([]);
 const failed=(e:Event,id:string)=>{const img=e.currentTarget as HTMLImageElement,small=new URL(photo(id,true),location.href).href;if(img.src===small)lost=[...lost,id];else img.src=small};
 const panel=()=>document.querySelector<HTMLElement>('[data-lk-panel]'),behind=()=>document.querySelector<HTMLElement>('[data-slot=dialog-overlay]');
 let n=$state(0);let near=$state<''|'mouse'|'finger'>('');let copied=$state(false);
 let row=$state.raw<CarouselAPI|undefined>();
 $effect(()=>{const r=row;if(!r)return;const on=()=>{n=r.selectedScrollSnap();near=''};r.on('select',on);return()=>{r.off('select',on)}});
 let code=$derived(item?codeOf(item):'');let head=$derived(item?headOf(item):'');
 let facts=$derived((item?.facts??[]).filter(f=>f[0]!=='Code'&&!(f[0]==='Category'&&f[1]===head)));

 // Near, the photo stands where it was pressed: under a mouse it follows the pointer, under a finger it scrolls in its frame.
 const spot=(node:HTMLElement,e:MouseEvent)=>{const r=node.getBoundingClientRect(),fx=(e.clientX-r.left)/r.width,fy=(e.clientY-r.top)/r.height;node.style.setProperty('--ox',`${fx*100}%`);node.style.setProperty('--oy',`${fy*100}%`);return [fx,fy]};
 async function press(e:MouseEvent){
  const node=e.currentTarget as HTMLElement;
  if(near){near='';return}
  const [fx,fy]=spot(node,e);near=matchMedia('(pointer: coarse)').matches?'finger':'mouse';
  if(near==='finger'){await tick();node.scrollTo({left:fx*node.scrollWidth-node.clientWidth/2,top:fy*node.scrollHeight-node.clientHeight/2})}
 }
 const key=(e:KeyboardEvent)=>{if(e.key==='ArrowRight'){e.preventDefault();step(1)}else if(e.key==='ArrowLeft'){e.preventDefault();step(-1)}};

 let ask=$derived(item?`Hello ${business}, I would like to know more about ${item.title}${code?` (${code})`:''}: ${url}`:'');
 async function share(){
  if(!item)return;
  try{if(navigator.share&&matchMedia('(pointer: coarse)').matches){await navigator.share({title:`${item.title} · ${business}`,url});return}await navigator.clipboard.writeText(url);copied=true;setTimeout(()=>copied=false,2200)}catch{/* closed without sending */}
 }
</script>

{#snippet actions(css:string)}
 <div class={['flex flex-wrap items-center gap-2.5',css]}>
  {#if whatsapp}<Button size="lg" class="h-12 flex-1 rounded-full px-6 text-base transition active:scale-95 lg:flex-none" href={`https://wa.me/${whatsapp}?text=${encodeURIComponent(ask)}`} target="_blank" rel="noopener noreferrer"><MessageCircle class="size-5"/>Ask on WhatsApp</Button>{/if}
  {#if phone}<Button size="lg" variant={whatsapp?'secondary':'default'} class={['h-12 rounded-full text-base transition active:scale-95',whatsapp?'w-12 px-0 sm:w-auto sm:px-6':'flex-1 px-6 lg:flex-none']} aria-label="Call" href={`tel:${phone.replace(/[^\d+]/g,'')}`}><Phone class="size-5"/><span class={[whatsapp&&'max-sm:hidden']}>Call</span></Button>{/if}
  <Button size="icon-lg" variant="secondary" class="size-12 rounded-full transition active:scale-95" aria-label={copied?'Link copied':'Share'} title={copied?'Link copied':'Share'} onclick={share}>{#if copied}<Check/>{:else}<Share2/>{/if}</Button>
 </div>
{/snippet}

<Dialog.Root bind:open={()=>!!x,v=>{if(!v&&x)close()}}>
 <Dialog.Content showCloseButton={false} onkeydown={key} data-lk-panel class={['flex max-h-[94dvh] flex-col gap-0 overflow-hidden p-0 max-sm:h-[94dvh] max-sm:max-h-[94dvh] max-sm:overflow-hidden max-sm:rounded-t-[1.25rem] max-sm:p-0 sm:max-w-[min(40rem,94vw)] sm:rounded-[1.75rem] lg:h-[min(46rem,90dvh)] lg:max-w-[min(72rem,94vw)]']}>
  {#if item}
   <div class="absolute top-3 right-3 z-20 flex items-center gap-1.5 sm:top-4 sm:right-4">
    {#if count>1&&place>=0}<Button variant="secondary" size="icon" class="size-10 rounded-full bg-secondary/80 backdrop-blur" aria-label="Previous product" onclick={()=>step(-1)}><ChevronLeft/></Button><Button variant="secondary" size="icon" class="size-10 rounded-full bg-secondary/80 backdrop-blur" aria-label="Next product" onclick={()=>step(1)}><ChevronRight/></Button>{/if}
    <Button variant="secondary" size="icon" class="size-10 rounded-full bg-secondary/80 backdrop-blur" aria-label="Close" onclick={close}><X/></Button>
   </div>
   <!-- On a wide screen the one row is as tall as the panel, never as tall as the photo: a tall one ran out of it below. -->
   <div style={`--shape:${shape.toFixed(4)}`} class="lk-open min-h-0 flex-1 overflow-y-auto overscroll-contain lg:grid lg:grid-rows-[minmax(0,1fr)] lg:overflow-hidden" {@attach pull({moves:panel,dims:behind,may:e=>!near&&matchMedia('(max-width: 639.98px)').matches&&(e.currentTarget as HTMLElement).scrollTop<=0,close})}>
    <div class="relative overflow-hidden bg-muted lg:h-full">
     <span class="absolute top-2 left-1/2 z-10 h-1 w-9 -translate-x-1/2 rounded-full bg-foreground/25 sm:hidden"></span>
     {#if item.photos.length}
      {#key item.id}
       <Carousel.Root style={`--side:${side}`} opts={{duration:26,watchDrag:()=>!near}} setApi={a=>row=a} class="lk-turn lg:h-full lg:[&>[data-slot=carousel-content]]:h-full">
        <Carousel.Content class="ms-0 lg:h-full">
         {#each item.photos as id,i (i)}<Carousel.Item class="relative overflow-hidden ps-0">
          {#if !lost.includes(id)}<img src={photo(id,true)} alt="" aria-hidden="true" loading={i<2?'eager':'lazy'} decoding="async" draggable="false" class={['lk-rest',(flying||!rest[id])&&'opacity-0']} onload={e=>behindIt(e,id)}/>{/if}
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
          <div class={['lk-shot relative aspect-(--shape) max-h-[62dvh] w-full overflow-hidden lg:aspect-auto lg:h-full lg:max-h-none',near?'cursor-zoom-out':'cursor-zoom-in']} data-first={i===0||undefined} data-shown={i===n||undefined} data-near={(i===n&&near)||undefined} onclick={press} onpointermove={e=>{if(near==='mouse')spot(e.currentTarget,e)}} onpointerleave={()=>{if(near==='mouse')near=''}}>
           <!-- Its small copy, which is here already, stands behind it until it has loaded; then no longer, or it would show
                through a photo cut out of its background. -->
           {#if lost.includes(id)}<span class="grid size-full place-items-center text-8xl font-semibold tracking-tight text-foreground/15" translate="no">{initials(item.title)}</span>
           {:else}<img src={photo(id)} alt={`${item.title}, photo ${i+1} of ${item.photos.length}`} loading={i<2?'eager':'lazy'} decoding="async" draggable="false" class={['size-full object-contain',flying&&'invisible']} style:background={`url("${photo(id,true)}") center / contain no-repeat`} onload={e=>(e.currentTarget as HTMLElement).style.background='none'} onerror={e=>failed(e,id)}/>{/if}
          </div>
         </Carousel.Item>{/each}
        </Carousel.Content>
       </Carousel.Root>
      {/key}
      {#if item.photos.length>1}<div class="absolute inset-x-0 bottom-3 flex justify-center sm:bottom-5"><div class="no-scrollbar flex max-w-[92%] gap-1.5 overflow-x-auto rounded-2xl bg-background/70 p-1.5 backdrop-blur-xl">{#each item.photos as id,i (i)}<button type="button" class={['size-11 shrink-0 overflow-hidden rounded-xl bg-muted ring-2 transition-[box-shadow,opacity] duration-300 sm:size-13',i===n?'ring-foreground':'opacity-60 ring-transparent hover:opacity-100']} aria-label={`Photo ${i+1}`} aria-current={i===n||undefined} onclick={()=>row?.scrollTo(i,still())}><img src={photo(id,true)} alt="" decoding="async" class="size-full object-cover" onerror={e=>(e.currentTarget as HTMLElement).style.visibility='hidden'}/></button>{/each}</div></div>{/if}
     {:else}<div class="grid aspect-video place-items-center text-8xl font-semibold tracking-tight text-foreground/15 lg:aspect-auto lg:h-full" translate="no">{initials(item.title)}</div>{/if}
    </div>
    <div class="px-5 pt-6 pb-8 sm:px-8 lg:h-full lg:overflow-y-auto lg:overscroll-contain lg:px-10 lg:pt-20 lg:pb-10">
     {#key item.id}
      <div class="lk-come" style:--n={2} translate="no">
       {#if head}<p class="text-base text-muted-foreground">{head}</p>{/if}
       <Dialog.Title class="mt-1 text-3xl leading-[1.08] font-semibold tracking-[-0.03em] wrap-break-word sm:text-4xl lg:text-[2.75rem]">{item.title}</Dialog.Title>
       {#if code}<p class="mt-2 text-base text-muted-foreground tabular-nums">{code}</p>{/if}
      </div>
      <div class="lk-come max-lg:hidden" style:--n={3}>{@render actions('mt-7')}</div>
      {#if facts.length}<dl class="lk-come mt-7 divide-y border-y text-base" style:--n={4} translate="no">{#each facts as [label,value],i (i)}<div class="grid grid-cols-[7.5rem_minmax(0,1fr)] gap-3 py-3"><dt class="text-muted-foreground" translate="yes">{label}</dt><dd class="font-medium break-words whitespace-pre-line tabular-nums">{value}</dd></div>{/each}</dl>{/if}
      {#if item.notes}<p class="lk-come mt-6 text-base leading-relaxed break-words whitespace-pre-line text-muted-foreground" style:--n={5} translate="no">{item.notes}</p>{/if}
     {/key}
    </div>
   </div>
   {@render actions('shrink-0 border-t bg-background/80 px-4 pt-3 pb-[calc(0.75rem+env(safe-area-inset-bottom,0px))] backdrop-blur-xl lg:hidden')}
  {/if}
 </Dialog.Content>
</Dialog.Root>
