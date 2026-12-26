<script lang="ts">
 import { onDestroy, onMount, tick, untrack } from 'svelte';
 import { Button } from '$lib/components/ui/button';
 import { api, type Reply } from '$lib/api';
 import { fileUrl, type StorageItem } from '$lib/storage';
 // A video of Storage. It starts at once, in the copy that suits the line and the screen, and goes down to a smaller copy where it stops
 // to load; the server keeps a 720p and a 360p one beside each video (storage.rs). Changing the copy goes on from the same moment.
 let {item,onfresh=()=>{}}:{item:StorageItem;onfresh?:(item:StorageItem)=>void}=$props();
 const all=['original','medium','low'] as const;type Quality=typeof all[number];
 const names:Record<Quality,string>={original:'Original',medium:'720p',low:'360p'};
 let video=$state<HTMLVideoElement|null>(null);let failed=$state(false);let loading=$state(false);let shut=false;
 let offered=$derived(all.filter(q=>(item.qualities??['original']).includes(q)));
 // One the person chose stays; else the line decides.
 let chosen=false;let quality=$state<Quality>(untrack(first));
 function first():Quality{
  const line=(navigator as unknown as {connection?:{effectiveType?:string;downlink?:number;saveData?:boolean}}).connection,speed=line?.downlink??10;
  // held: the copy the last video had to go down to, on this device today.
  let held:{q?:Quality;on?:string}={};try{held=JSON.parse(localStorage.getItem('annex:video')??'{}')??{}}catch{/* nothing is kept */}
  let want=line?.saveData||/2g/.test(line?.effectiveType??'')||speed<1.5?2:line?.effectiveType==='3g'||speed<5||item.size>60<<20||innerWidth<800?1:0;
  if(held.on===new Date().toDateString()&&held.q)want=Math.max(want,all.indexOf(held.q));
  return nearest(want)}
 // The copy asked for, else the next larger one there is.
 function nearest(want:number):Quality{const have=item.qualities??['original'];for(let i=want;i>0;i--)if(have.includes(all[i]))return all[i];return 'original'}
 async function change(q:Quality){if(q===quality||!video)return;const at=video.currentTime,going=!video.paused&&!video.ended;failed=false;loading=true;quality=q;await tick();const v=video;if(!v)return;
  v.addEventListener('loadedmetadata',()=>{loading=false;if(at)v.currentTime=at;if(going)void v.play().catch(()=>{})},{once:true})}
 // Waiting more than a moment while it plays means the line does not carry this copy.
 let stall:ReturnType<typeof setTimeout>|undefined;
 const lower=()=>offered[offered.indexOf(quality)+1];
 function waits(){loading=true;clearTimeout(stall);stall=setTimeout(()=>{const next=lower();if(chosen||!next||video?.paused)return;try{localStorage.setItem('annex:video',JSON.stringify({q:next,on:new Date().toDateString()}))}catch{/* no storage */}void change(next)},2500)}
 function runs(){loading=false;clearTimeout(stall)}
 // Some phones film in a form not every browser plays; the copies are in one they all do.
 function broke(){if(shut)return;clearTimeout(stall);loading=false;const next=lower();if(next)void change(next);else failed=true}
 // A video just sent up gets its copies a little later: the player hears of them while it is open.
 onMount(()=>{void (async()=>{for(let i=0;i<30&&!shut&&(item.qualities?.length??1)<3;i++){
   try{const r=(await api<Reply<StorageItem>>(`/storage/${item.id}`)).data;if(shut)return;if((r.qualities?.length??1)>(item.qualities?.length??1)){onfresh(r);await tick();if(failed)void change(nearest(1))}}catch{return}
   await new Promise(done=>setTimeout(done,6000))}})()});
 onDestroy(()=>{shut=true;clearTimeout(stall);
  // The browser goes on loading a video taken off the page until its address goes too.
  if(video){video.pause();video.removeAttribute('src');video.load()}});
</script>

<div class="relative overflow-hidden rounded-md bg-black">
 <video bind:this={video} src={fileUrl(item,{inline:true,quality})} controls playsinline preload="auto" class="max-h-[70vh] min-h-48 w-full" onwaiting={waits} onplaying={runs} oncanplay={runs} onpause={()=>clearTimeout(stall)} onerror={broke}><track kind="captions"/></video>
 {#if loading&&!failed}<span class="pointer-events-none absolute inset-0 grid place-items-center" role="status" aria-label="Loading"><span class="size-10 animate-spin rounded-full border-4 border-white/30 border-t-white"></span></span>{/if}
 {#if failed}<p class="absolute inset-0 grid place-items-center bg-black/80 px-6 text-center text-sm text-white">{offered.length<3?'This browser does not play this kind of video. A copy that plays here is being made: wait a little, or download it.':'This browser does not play this video. Download it to watch it.'}</p>{/if}
</div>
{#if offered.length>1}<div class="flex flex-wrap items-center gap-1.5 text-xs" role="group" aria-label="Quality"><span class="label">Quality</span>{#each offered as q (q)}<Button size="sm" variant={quality===q?'default':'outline'} aria-pressed={quality===q} onclick={()=>{chosen=true;void change(q)}}>{names[q]}</Button>{/each}</div>{/if}
