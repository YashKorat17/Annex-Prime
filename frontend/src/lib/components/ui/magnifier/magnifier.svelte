<script lang="ts">
 import { ZoomIn } from '@lucide/svelte';
 // A photo with a magnifying glass: a mouse or pen over it shows a round lens of the full photo at zoom × its size where it points; a
 // finger taps to hold the lens and drags it about, and taps again to put it away.
 let {src,alt,zoom=2.5,lens=180,class:cls=''}:{src:string;alt:string;zoom?:number;lens?:number;class?:string}=$props();
 let box=$state<HTMLDivElement>();let on=$state(false);let x=$state(0);let y=$state(0);let w=$state(0);let h=$state(0);let held=$state(false);
 // Where the photo itself sits inside the box (object-contain leaves bands), so the lens shows what is under the pointer.
 let img=$state<HTMLImageElement>();
 function fit(){if(!img||!box)return {left:0,top:0,width:w,height:h};const r=box.getBoundingClientRect();const ratio=img.naturalWidth&&img.naturalHeight?img.naturalWidth/img.naturalHeight:r.width/r.height;
  let width=r.width,height=r.width/ratio;if(height>r.height){height=r.height;width=r.height*ratio}return {left:(r.width-width)/2,top:(r.height-height)/2,width,height}}
 let area=$state({left:0,top:0,width:0,height:0});
 function move(e:PointerEvent){if(!box)return;const r=box.getBoundingClientRect();w=r.width;h=r.height;area=fit();x=Math.min(Math.max(e.clientX-r.left,area.left),area.left+area.width);y=Math.min(Math.max(e.clientY-r.top,area.top),area.top+area.height)}
 function enter(e:PointerEvent){if(e.pointerType==='touch')return;on=true;move(e)}
 function leave(e:PointerEvent){if(e.pointerType==='touch'||held)return;on=false}
 function down(e:PointerEvent){if(e.pointerType!=='touch')return;held=!held;on=held;if(held){move(e);box?.setPointerCapture(e.pointerId)}}
 function drag(e:PointerEvent){if(e.pointerType==='touch'&&!held)return;if(on)move(e)}
 let bg=$derived(`background-image:url("${src}");background-size:${area.width*zoom}px ${area.height*zoom}px;background-position:${-((x-area.left)*zoom-lens/2)}px ${-((y-area.top)*zoom-lens/2)}px;width:${lens}px;height:${lens}px;left:${x-lens/2}px;top:${y-lens/2}px`);
</script>

<div bind:this={box} class={['relative select-none',held?'touch-none':'',cls]} role="img" aria-label={alt} onpointerenter={enter} onpointerleave={leave} onpointermove={drag} onpointerdown={down}>
 <img bind:this={img} {src} {alt} class="size-full object-contain" draggable="false"/>
 {#if on}<div class="pointer-events-none absolute z-10 rounded-full border-2 border-white bg-white bg-no-repeat shadow-[0_0_0_1px_rgba(0,0,0,.25),0_8px_24px_rgba(0,0,0,.3)]" style={bg}></div>{/if}
 {#if !on}<span class="pointer-events-none absolute right-2 bottom-2 inline-flex items-center gap-1 rounded-full bg-black/70 px-2 py-0.5 text-[11px] font-medium text-white"><ZoomIn class="size-3.5"/><span class="hidden sm:inline">Point to zoom</span><span class="sm:hidden">Tap to zoom</span></span>{/if}
</div>
