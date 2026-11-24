<script lang="ts">
 import { untrack } from 'svelte';
 import { X, ChevronLeft, ChevronRight, Eye, Trash2, Pause, Play, Volume2, VolumeX } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import Avatar from './Avatar.svelte';
 import { viewer, closeStories, markSeen, mediaSrc, ago, captionParts, getViews, deletePost, loadStories, type Viewer } from '$lib/posts.svelte';
 // Stories full screen, as on Instagram: bars along the top, a photo for 5 seconds or a video for its length, then the next;
 // tap the right side for the next, the left for the one before; hold to pause; Escape closes. After a ring's last story the
 // next ring plays. Each story opened counts once for its owner; the owner sees who saw it. A part of a long video plays its
 // minute of the one file (clip) and moves on at its end.
 const photoMs=5000;
 let ring=$derived(viewer.ring>=0?viewer.rings[viewer.ring]:undefined);
 let story=$derived(ring?.stories[viewer.story]);
 let progress=$state(0);let paused=$state(false);let muted=$state(true);let video=$state<HTMLVideoElement|null>(null);
 let seenBy=$state<Viewer[]|null>(null);let busy=$state(false);
 let started=0,elapsed=0,frame=0;
 function next(){if(!ring)return;if(viewer.story<ring.stories.length-1)viewer.story++;else if(viewer.ring<viewer.rings.length-1){viewer.ring++;const r=viewer.rings[viewer.ring];const f=r.stories.findIndex(s=>!s.seen);viewer.story=f<0?0:f}else closeStories()}
 function prev(){if(!ring)return;if(viewer.story>0)viewer.story--;else if(viewer.ring>0){viewer.ring--;viewer.story=viewer.rings[viewer.ring].stories.length-1}else{progress=0;elapsed=0;started=performance.now()}}
 // Each story starts its clock afresh and counts as seen.
 $effect(()=>{const s=story;if(!s)return;progress=0;elapsed=0;started=performance.now();seenBy=null;untrack(()=>markSeen(s))});
 function tick(now:number){frame=requestAnimationFrame(tick);if(!story||paused)return;
  if(story.media[0]?.video){if(!video)return;const c=story.clip;
   if(c){progress=Math.max(0,Math.min(1,(video.currentTime-c.from)/Math.max(0.1,c.to-c.from)));if(video.currentTime>=c.to-0.05&&!video.paused)next()}
   else if(video.duration)progress=video.currentTime/video.duration;return}
  progress=Math.min(1,(elapsed+now-started)/photoMs);if(progress>=1)next()}
 $effect(()=>{if(viewer.ring<0)return;frame=requestAnimationFrame(tick);return()=>cancelAnimationFrame(frame)});
 function pause(on:boolean){if(on===paused)return;paused=on;if(on){elapsed+=performance.now()-started;video?.pause()}else{started=performance.now();void video?.play().catch(()=>{})}}
 function key(e:KeyboardEvent){if(viewer.ring<0)return;if(e.key==='Escape')closeStories();else if(e.key==='ArrowRight')next();else if(e.key==='ArrowLeft')prev();else if(e.key===' '){e.preventDefault();pause(!paused)}}
 async function showViews(){if(!story)return;pause(true);try{seenBy=(await getViews(story.id)).data}catch(e){toast.error((e as Error).message)}}
 async function remove(){if(!story||busy)return;busy=true;try{toast.success((await deletePost(story.id)).message);closeStories();await loadStories(true)}catch(e){toast.error((e as Error).message)}finally{busy=false}}
 // Holding a finger or the mouse down pauses; a quick tap moves on or back by the side it lands on.
 let downAt=0;
 const down=()=>{downAt=performance.now();pause(true)};
 function up(e:PointerEvent){const held=performance.now()-downAt>250;pause(false);if(held)return;const box=(e.currentTarget as HTMLElement).getBoundingClientRect();if(e.clientX-box.left<box.width/3)prev();else next()}
</script>
<svelte:window onkeydown={key}/>
{#if ring&&story}
 <div class="fixed inset-0 z-[60] grid place-items-center bg-neutral-950 text-white" role="dialog" aria-modal="true" aria-label={`Stories of ${ring.name}`}>
  <!-- Beside the frame on wider screens; on a phone the frame fills the screen and Close sits in its top row. -->
  <button type="button" class="absolute top-3 right-3 z-20 hidden size-10 place-items-center rounded-full hover:bg-white/10 sm:grid" aria-label="Close" onclick={closeStories}><X/></button>
  {#if viewer.ring>0||viewer.story>0}<button type="button" class="absolute left-3 z-20 hidden size-10 place-items-center rounded-full bg-white/15 hover:bg-white/25 sm:grid" aria-label="Previous" onclick={prev}><ChevronLeft/></button>{/if}
  <button type="button" class="absolute right-3 z-20 hidden size-10 place-items-center rounded-full bg-white/15 hover:bg-white/25 sm:grid" aria-label="Next" onclick={next}><ChevronRight/></button>
  <div class="relative h-full max-h-[min(100dvh,56rem)] w-full max-w-[calc(min(100dvh,56rem)*9/16)] overflow-hidden bg-neutral-900 sm:rounded-xl">
   {#key story.id}
    {#if story.media[0]?.video}<!-- svelte-ignore a11y_media_has_caption --><video bind:this={video} src={mediaSrc(story)+(story.clip?`#t=${story.clip.from},${story.clip.to}`:'')} poster={story.media[0].thumb&&!story.clip?.from?mediaSrc(story,0,true):undefined} class="absolute inset-0 size-full object-contain" autoplay playsinline {muted} onended={next} onloadedmetadata={e=>{const v=e.currentTarget as HTMLVideoElement;if(story?.clip&&Math.abs(v.currentTime-story.clip.from)>0.5)v.currentTime=story.clip.from}}></video>
    {:else}<img src={mediaSrc(story)} alt={story.caption||`Story of ${ring.name}`} class="absolute inset-0 size-full object-contain"/>{/if}
   {/key}
   <div class="absolute inset-0 z-10 select-none" role="presentation" onpointerdown={down} onpointerup={up} onpointerleave={()=>paused&&pause(false)}></div>
   <div class="pointer-events-none absolute inset-x-0 top-0 z-10 bg-gradient-to-b from-black/60 to-transparent px-3 pt-3 pb-8">
    <div class="flex gap-1">{#each ring.stories as s,i (s.id)}<span class="h-0.5 flex-1 overflow-hidden rounded bg-white/35"><span class="block h-full bg-white" style:width={`${i<viewer.story?100:i===viewer.story?progress*100:0}%`}></span></span>{/each}</div>
    <div class="pointer-events-auto mt-3 flex items-center gap-2">
     <a href={ring.mine?'/profile':`/profile/${ring.id}`} onclick={closeStories} class="flex min-w-0 items-center gap-2"><Avatar name={ring.name} logo={ring.logo} size={34}/>{#if ring.mine}<span class="truncate text-sm font-semibold">Your story</span>{:else}<span class="truncate text-sm font-semibold" translate="no">{ring.name}</span>{/if}</a>
     <span class="text-xs text-white/70">{ago(story.at)}{#if story.parts&&story.parts>1} · part {story.part}/{story.parts}{/if}</span>
     <span class="ml-auto flex items-center gap-1">
      <button type="button" class="grid size-8 place-items-center rounded-full hover:bg-white/10" aria-label={paused?'Play':'Pause'} onclick={()=>pause(!paused)}>{#if paused}<Play class="size-4"/>{:else}<Pause class="size-4"/>{/if}</button>
      {#if story.media[0]?.video}<button type="button" class="grid size-8 place-items-center rounded-full hover:bg-white/10" aria-label={muted?'Sound on':'Sound off'} onclick={()=>muted=!muted}>{#if muted}<VolumeX class="size-4"/>{:else}<Volume2 class="size-4"/>{/if}</button>{/if}
      <button type="button" class="grid size-8 place-items-center rounded-full hover:bg-white/10 sm:hidden" aria-label="Close" onclick={closeStories}><X class="size-5"/></button>
     </span>
    </div>
   </div>
   {#if story.caption||story.mine}
    <div class="absolute inset-x-0 bottom-0 z-10 bg-gradient-to-t from-black/70 to-transparent px-4 pt-10 pb-4">
     {#if story.caption}<p class="text-sm leading-snug break-words whitespace-pre-line" translate="no">{#each captionParts(story.caption) as part}{#if part.tag}<a class="font-semibold text-sky-300 hover:underline" href={`/tags/${encodeURIComponent(part.tag)}`} onclick={closeStories}>{part.text}</a>{:else}{part.text}{/if}{/each}</p>{/if}
     {#if story.mine}<div class="mt-3 flex items-center gap-2">
      <button type="button" class="flex items-center gap-1.5 rounded-full bg-white/15 px-3 py-1.5 text-sm hover:bg-white/25" onclick={showViews}><Eye class="size-4"/>Seen by {story.views??0}</button>
      <button type="button" class="ml-auto flex items-center gap-1.5 rounded-full bg-white/15 px-3 py-1.5 text-sm hover:bg-white/25" disabled={busy} onclick={remove}><Trash2 class="size-4"/>{busy?'Deleting…':'Delete'}</button>
     </div>{/if}
    </div>
   {/if}
   {#if seenBy}
    <div class="absolute inset-x-0 bottom-0 z-20 max-h-[60%] overflow-y-auto rounded-t-xl bg-white p-4 text-black">
     <div class="mb-2 flex items-center justify-between"><h3 class="font-semibold">Seen by {seenBy.length}</h3><button type="button" class="grid size-8 place-items-center rounded-full hover:bg-black/5" aria-label="Close the list" onclick={()=>{seenBy=null;pause(false)}}><X class="size-4"/></button></div>
     <ul class="grid gap-2">{#each seenBy as v}<li class="flex items-center gap-2"><Avatar name={v.company} logo={v.logo} size={32}/><span class="min-w-0 flex-1"><span class="block truncate text-sm font-medium" translate="no">{v.company}</span><span class="block truncate text-xs text-neutral-500" translate="no">{v.name}</span></span><span class="text-xs text-neutral-500">{ago(v.at)}</span></li>{:else}<li class="text-sm text-neutral-500">Nobody yet. Customers and suppliers on AnnexOne see your story on their overview for 24 hours.</li>{/each}</ul>
    </div>
   {/if}
  </div>
 </div>
{/if}
