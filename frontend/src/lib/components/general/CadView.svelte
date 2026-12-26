<script lang="ts">
 import { onDestroy, onMount, tick, untrack } from 'svelte';
 import { Box, Maximize, Orbit, RotateCcw } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { cadShape, cadTones, viewLimit, type CadTone } from '$lib/cadimage';
 import type { CadScene } from '$lib/cadscene';
 import type { StorageItem } from '$lib/storage';
 import { bytes } from '$lib/types';
 // A CAD file in 3D, to turn and look at closely, in the metal one chooses. The browser reads and draws it (cadimage.ts, cadscene.ts); what
 // it does not read says why. A file over 100 MB (viewLimit) waits for a click, as it takes long to come and much of the device's memory.
 let {item}:{item:StorageItem}=$props();
 let box=$state<HTMLDivElement|null>(null);let frame=$state<HTMLDivElement|null>(null);let scene:CadScene|undefined;let gone=false;
 let percent=$state(0);let failed=$state('');let note=$state('');let size=$state('');let ready=$state(false);let spinning=$state(false);
 let tone=$state<CadTone>(untrack(()=>/silver/i.test(`${item.specs?.category??''} ${item.name}`)?'silver':'gold'));
 let waits=$state(untrack(()=>item.size>viewLimit));
 async function open(){waits=false;await tick();
  try{const [shape,{CadScene}]=await Promise.all([cadShape(item,n=>percent=n),import('$lib/cadscene')]);
   if(gone||!box)return;
   // Failing here, the browser has no graphics card to draw with, or it is switched off.
   try{scene=new CadScene(box,shape.tri,tone)}catch(e){throw e instanceof Error&&/no shape/.test(e.message)?e:new Error('This browser cannot show 3D. Try Chrome, Edge or Safari, up to date.')}
   note=shape.note??'';if(shape.mm)size=`${scene.size.map(n=>+n.toFixed(2)).join(' × ')} mm`;ready=true}
  catch(e){if(!gone)failed=(e as Error).message}}
 onMount(()=>{if(!waits)void open()});
 onDestroy(()=>{gone=true;scene?.close()});
 function paint(t:CadTone){tone=t;scene?.tone(t)}
 function spin(){spinning=!spinning;scene?.spin(spinning)}
 const whole=()=>void(document.fullscreenElement?document.exitFullscreen():frame?.requestFullscreen());
</script>

{#if waits}<div class="grid justify-items-center gap-2 rounded-md border border-dashed px-4 py-8 text-center"><Box class="text-muted-foreground size-8"/><p class="font-medium">This file is {bytes(item.size)}</p><p class="label max-w-md text-sm">Files over 100 MB do not open in 3D by themselves. It can take a while and much of this device’s memory; on a phone it may close the page.</p><Button variant="outline" onclick={()=>void open()}>Open anyway</Button></div>
{:else if failed}<p class="label rounded-md border border-dashed px-4 py-8 text-center">{failed}</p>
{:else}<div bind:this={frame} class="relative overflow-hidden rounded-md border bg-linear-to-b from-white to-neutral-200 [&:fullscreen]:rounded-none">
 <div bind:this={box} class="h-[55vh] min-h-64 w-full cursor-grab active:cursor-grabbing in-[:fullscreen]:h-dvh" role="img" aria-label={`${item.name} in 3D`}></div>
 {#if !ready}<p class="label pointer-events-none absolute inset-0 grid place-items-center" role="status">{percent<100?`Opening in 3D… ${percent}%`:'Reading the shape…'}</p>
 {:else}<div class="absolute inset-x-2 bottom-2 flex flex-wrap items-center justify-between gap-2">
  <div class="flex gap-1.5 rounded-full bg-white/85 p-1 shadow-sm" role="group" aria-label="Metal">{#each Object.entries(cadTones) as [key,t] (key)}<button type="button" class={['size-7 rounded-full border-2 pointer-coarse:size-9',tone===key?'border-foreground':'border-white']} style:background-color={`rgb(${t.rgb.join(',')})`} aria-label={t.label} title={t.label} aria-pressed={tone===key} onclick={()=>paint(key as CadTone)}></button>{/each}</div>
  {#if size}<span class="rounded bg-white/85 px-2 py-1 text-xs tabular-nums shadow-sm" translate="no">{size}</span>{/if}
  <div class="flex gap-1"><Button size="icon-sm" variant={spinning?'default':'outline'} aria-label="Turn it by itself" title="Turn it by itself" aria-pressed={spinning} onclick={spin}><Orbit/></Button><Button size="icon-sm" variant="outline" aria-label="Back to the first view" title="Back to the first view" onclick={()=>scene?.reset()}><RotateCcw/></Button>{#if document.fullscreenEnabled}<Button size="icon-sm" variant="outline" aria-label="Full screen" title="Full screen" onclick={whole}><Maximize/></Button>{/if}</div>
 </div>{/if}
</div>{#if note}<p class="label text-sm">{note}</p>{/if}{/if}
