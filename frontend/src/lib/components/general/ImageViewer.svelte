<script lang="ts">
 // A product's photos full screen over any page (imageview.svelte.ts opens it), as in Apple's Photos: a photo grows out of the
 // thumbnail that was pressed and goes back into it. Left and right arrows, the buttons or a swipe go through them, each following
 // the finger. A press brings the photo near at that spot (and back), two fingers bring it as near as they are spread, and one
 // finger then moves it about. Escape, the cross or a pull down closes it.
 import { onDestroy, tick, untrack } from 'svelte';
 import { Dialog as DialogPrimitive } from 'bits-ui';
 import { ChevronLeft, ChevronRight, ExternalLink, X, ZoomIn, ZoomOut } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { calm, drawn, fly, land, shotOf } from '$lib/flight';
 import { imageView, type Origin } from '$lib/imageview.svelte';
 import { imageSrc } from '$lib/types';
 import { backCloses } from '$lib/backcloses';

 let open=$derived(!!imageView.current);
 // What was shown stays on the screen while it goes away.
 let v=$state.raw(untrack(()=>imageView.current));
 $effect.pre(()=>{if(imageView.current)v=imageView.current});
 let src=$derived(v?imageSrc(v.images[v.at]):'');
 let stage=$state<HTMLElement>();
 // The photo as it is looked at: how near, and moved by how much from the middle. drag and fall follow a finger that turns to
 // the next photo or pulls this one down; live is while a finger is on it, when nothing may lag behind it.
 let near=$state(1),tx=$state(0),ty=$state(0),drag=$state(0),fall=$state(0),live=$state(false);
 let zoomed=$derived(near>1.01);
 // While its photo travels to or from the thumbnail the viewer shows none.
 let flying=$state(false);
 const fit=()=>{near=1;tx=0;ty=0;drag=0;fall=0};
 $effect(()=>{void v?.at;untrack(fit)});

 const shown=()=>stage?.querySelector<HTMLImageElement>('[data-on] img');
 let turn=0,hidden:HTMLImageElement|null=null;
 // The thumbnail is empty while its photo is out of it.
 const show=()=>{if(hidden)hidden.style.visibility='';hidden=null};
 const hide=(o:Origin)=>{show();hidden=o.img;o.img.style.visibility='hidden'};
 $effect.pre(()=>{if(open)untrack(()=>void come())});
 async function come(){
  const mine=++turn,from=imageView.origin;land();show();fit();
  if(!from||calm()){flying=false;return}
  flying=true;await tick();
  let to:ReturnType<typeof shotOf>;
  for(let i=0;i<8&&!to&&mine===turn;i++){to=shotOf(shown(),stage,from.shot);if(!to)await drawn()}
  // The photo's place is its own box, inside the edge that the stage leaves around it.
  if(to&&mine===turn){to=shotOf(shown(),shown(),from.shot)??to;hide(from);await fly(from.shot,to)}
  if(mine===turn){show();flying=false}
 }
 async function close(){
  const o=imageView.origin,img=shown(),here=v&&o&&o.at===v.at&&o.img.isConnected&&!calm()&&!flying?shotOf(img):undefined;
  const mine=++turn;land();imageView.close();
  const to=here&&o?shotOf(o.img):undefined;
  if(!here||!to||!o){show();return}
  flying=true;hide(o);await fly(here,to,400);
  // The photo stays away from the viewer until that has gone too; opened again, it is shown afresh (come).
  if(mine===turn)show();
 }
 onDestroy(()=>{land();show()});

 // ---------- fingers, mouse and trackpad ----------
 const points=new Map<number,{x:number;y:number}>();
 let mode:''|'side'|'down'|'pan'|'pinch'='',x0=0,y0=0,tx0=0,ty0=0,near0=1,gap0=1,when=0,moved=false;
 const middle=()=>{const r=stage!.getBoundingClientRect();return {x:r.left+r.width/2,y:r.top+r.height/2}};
 // The photo as large as it stands when it is not near, and how far it may be moved then: to its own edges.
 const size=()=>{const img=shown();if(!img||!img.naturalWidth)return {w:0,h:0,s:1};const s=Math.min(img.offsetWidth/img.naturalWidth,img.offsetHeight/img.naturalHeight);return {w:img.naturalWidth*s,h:img.naturalHeight*s,s}};
 function hold(){const {w,h}=size(),mx=Math.max(0,(w*near-(stage?.clientWidth??0))/2),my=Math.max(0,(h*near-(stage?.clientHeight??0))/2);tx=Math.min(mx,Math.max(-mx,tx));ty=Math.min(my,Math.max(-my,ty))}
 // Nearer or farther with one spot of the photo staying where it is.
 function zoom(to:number,x:number,y:number,s=near,fx=tx,fy=ty){const c=middle(),px=x-c.x,py=y-c.y;near=to;tx=px-(px-fx)*to/s;ty=py-(py-fy)*to/s}
 function press(x:number,y:number){if(zoomed){fit();return}const full=size().s;zoom(Math.min(8,Math.max(2.5,full?1/full:1)),x,y);hold()}
 const button=()=>{const c=middle();press(c.x,c.y)};
 const begin=()=>{const [a,b]=[...points.values()];mode=b?'pinch':zoomed?'pan':'';tx0=tx;ty0=ty;near0=near;if(b){x0=(a.x+b.x)/2;y0=(a.y+b.y)/2;gap0=Math.max(1,Math.hypot(a.x-b.x,a.y-b.y))}else if(a){x0=a.x;y0=a.y}};
 function down(e:PointerEvent){if(e.button||points.size>1||flying)return;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);if(!points.size){moved=false;when=e.timeStamp}else moved=true;points.set(e.pointerId,{x:e.clientX,y:e.clientY});drag=0;fall=0;begin()}
 function move(e:PointerEvent){
  if(!points.has(e.pointerId))return;
  points.set(e.pointerId,{x:e.clientX,y:e.clientY});
  const [a,b]=[...points.values()];
  if(mode==='pinch'&&b){live=true;const x=(a.x+b.x)/2,y=(a.y+b.y)/2;zoom(Math.min(8,Math.max(0.7,near0*Math.hypot(a.x-b.x,a.y-b.y)/gap0)),x0,y0,near0,tx0,ty0);tx+=x-x0;ty+=y-y0;return}
  const dx=e.clientX-x0,dy=e.clientY-y0;
  if(!moved&&Math.hypot(dx,dy)<7)return;
  moved=true;
  if(!mode&&e.pointerType!=='mouse')mode=Math.abs(dx)>Math.abs(dy)?(v&&v.images.length>1?'side':''):dy>0?'down':'';
  if(!mode)return;
  live=true;
  if(mode==='pan'){tx=tx0+dx;ty=ty0+dy;hold()}else if(mode==='side')drag=dx;else fall=Math.max(0,dy);
 }
 function up(e:PointerEvent){
  if(!points.delete(e.pointerId))return;
  const was=mode,fast=(d:number)=>Math.abs(d)>24&&Math.abs(d)/Math.max(1,e.timeStamp-when)>0.45;
  if(points.size){begin();return}
  mode='';
  if(e.type==='pointercancel'){live=false;if(zoomed)hold();else fit();return}
  if(was==='down'&&(fall>110||fast(fall))){void close();live=false;return}
  live=false;
  if(was==='side'){const by=drag;drag=0;if(Math.abs(by)>70||fast(by))imageView.step(by<0?1:-1)}
  else if(was==='down')fall=0;
  else if(was==='pinch'||was==='pan'){if(near<1.05)fit();else hold()}
  if(!moved)press(e.clientX,e.clientY);
 }
 // Two fingers on a trackpad: spread they bring it nearer (the browser sends that as Ctrl and the wheel), moved they move it.
 const wheel=(node:HTMLElement)=>{const on=(e:WheelEvent)=>{if(!e.ctrlKey&&!zoomed)return;e.preventDefault();if(e.ctrlKey){zoom(Math.min(8,Math.max(1,near*Math.exp(-e.deltaY*0.01))),e.clientX,e.clientY);if(!zoomed)fit()}else{tx-=e.deltaX;ty-=e.deltaY}hold()};node.addEventListener('wheel',on,{passive:false});return()=>node.removeEventListener('wheel',on)};
 const key=(e:KeyboardEvent)=>{if(e.key==='ArrowLeft'){e.preventDefault();imageView.step(-1)}else if(e.key==='ArrowRight'){e.preventDefault();imageView.step(1)}};
 // Photos beside the one on show wait there, so the next one is in sight as soon as the finger moves.
 let around=$derived(v?v.images.map((image,i)=>({image,i})).filter(p=>Math.abs(p.i-v!.at)<2):[]);
</script>

<DialogPrimitive.Root bind:open={()=>open,o=>{if(!o&&open)void close()}}>
 <DialogPrimitive.Portal>
  <DialogPrimitive.Overlay data-slot="viewer-overlay" class="data-open:animate-in data-closed:animate-out data-closed:fade-out-0 data-open:fade-in-0 fixed inset-0 z-50 bg-black duration-300 fill-mode-forwards" style={`background-color:rgb(0 0 0 / ${Math.max(0.3,1-fall/500)})`}/>
  <DialogPrimitive.Content data-slot="viewer-content" class="data-open:animate-in data-closed:animate-out data-closed:fade-out-0 data-open:fade-in-0 fixed inset-0 z-50 grid grid-rows-[auto_minmax(0,1fr)_auto] text-white outline-none duration-300 fill-mode-forwards" onkeydown={key} {@attach backCloses}>
   {#if v}
    <header class="z-10 flex items-center gap-2 px-3 pt-[calc(0.5rem+var(--safe-top,0px))] pb-2 sm:px-4">
     <div class="min-w-0 flex-1">
      <DialogPrimitive.Title class="truncate font-semibold">{v.title||'Photo'}</DialogPrimitive.Title>
      <DialogPrimitive.Description class="text-xs text-white/70">{v.images.length>1?`Photo ${v.at+1} of ${v.images.length}`:'Photo'}{v.images.length>1?' · arrows or swipe for the others':''}</DialogPrimitive.Description>
     </div>
     <Button variant="ghost" size="icon" class="text-white hover:bg-white/15 hover:text-white" aria-label={zoomed?'Fit to the screen':'Show at full size'} title={zoomed?'Fit to the screen':'Show at full size'} onclick={button}>{#if zoomed}<ZoomOut/>{:else}<ZoomIn/>{/if}</Button>
     <Button variant="ghost" size="icon" class="text-white hover:bg-white/15 hover:text-white" href={src} target="_blank" rel="noopener" aria-label="Open the photo in a new tab" title="Open in a new tab"><ExternalLink/></Button>
     <DialogPrimitive.Close class="grid size-9 place-items-center rounded-md hover:bg-white/15" aria-label="Close"><X class="size-5"/></DialogPrimitive.Close>
    </header>
    <div class="relative min-h-0">
     <!-- svelte-ignore a11y_no_static_element_interactions -->
     <!-- Absolutely placed, so the photo's box has a definite height and the whole photo fits inside it. A photo brought near is cut
          at its edges: it would cover the title and the buttons. -->
     <div bind:this={stage} class={['absolute inset-0 touch-none select-none',zoomed?['overflow-hidden',live?'cursor-grabbing':'cursor-zoom-out']:'cursor-zoom-in']} onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up} {@attach wheel}>
      {#each around as p (p.i)}{const on=$derived(p.i===v.at)}
       <div class={['absolute inset-0 p-2 sm:p-4',!live&&'transition-transform duration-450 ease-(--ease-sheet) motion-reduce:transition-none',!on&&'pointer-events-none']} data-on={on||undefined} style:transform={`translate3d(calc(${(p.i-v.at)*105}% + ${drag}px), 0, 0)`}>
        <!-- Its small copy, which is here already, stands behind it until it has loaded. -->
        <img src={imageSrc(p.image)} alt={`${v.title||'Photo'} ${p.i+1}`} draggable="false" decoding="async" class={['size-full object-contain',!live&&'transition-transform duration-350 ease-(--ease-sheet) motion-reduce:transition-none',on&&flying&&'invisible']} style:transform={on?`translate3d(${tx}px, ${ty+fall}px, 0) scale(${near*Math.max(0.75,1-fall/1200)})`:'none'} style:background={p.image.startsWith('data:')?undefined:`url("${imageSrc(p.image,true)}") center / contain no-repeat content-box`} onload={e=>(e.currentTarget as HTMLElement).style.background='none'}/>
       </div>{/each}
     </div>
     {#if v.images.length>1}
      <Button variant="secondary" size="icon" class="absolute top-1/2 left-2 -translate-y-1/2 rounded-full bg-white/90 text-black shadow sm:left-4" aria-label="Previous photo" onclick={()=>imageView.step(-1)}><ChevronLeft/></Button>
      <Button variant="secondary" size="icon" class="absolute top-1/2 right-2 -translate-y-1/2 rounded-full bg-white/90 text-black shadow sm:right-4" aria-label="Next photo" onclick={()=>imageView.step(1)}><ChevronRight/></Button>
     {/if}
    </div>
    {#if v.images.length>1}
     <div class="no-scrollbar z-10 flex justify-center-safe gap-2 overflow-x-auto px-3 pt-2 pb-[calc(0.75rem+var(--safe-bottom,0px))]" role="group" aria-label="All photos">
      {#each v.images as image,i (image+i)}<button type="button" class={['size-14 shrink-0 overflow-hidden rounded-md border-2 transition-[opacity,border-color,scale] duration-300 active:scale-95',i===v.at?'border-white':'border-transparent opacity-60 hover:opacity-100']} aria-label={`Photo ${i+1}`} aria-current={i===v.at||undefined} onclick={()=>imageView.go(i)}><img src={imageSrc(image,true)} alt="" loading="lazy" class="size-full object-cover"/></button>{/each}
     </div>
    {:else}<div class="pb-[var(--safe-bottom,0px)]"></div>{/if}
   {/if}
  </DialogPrimitive.Content>
 </DialogPrimitive.Portal>
</DialogPrimitive.Root>
