<script lang="ts">
 import { onMount } from 'svelte';
 import { Clapperboard, Play, Volume2, VolumeX } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import Avatar from './Avatar.svelte';
 import { getReels, mediaSrc, ago, captionParts, markSeen, type Post } from '$lib/posts.svelte';
 // Reels: the short videos of the company's customers and suppliers on AnnexOne, and its own, newest first, one a screen as on
 // Instagram. A few load first (the API sends six) and the next ones as the person nears the end, so a long feed never loads at
 // once. The reel in view plays, muted until sound is turned on; the rest wait. A tap pauses or plays it.
 let items=$state<Post[]>([]);let next=$state('');let network=$state(0);let error=$state('');let loaded=$state(false);let more=$state(false);
 let muted=$state(true);let paused=$state<Record<string,boolean>>({});
 async function load(){error='';try{const r=await getReels();items=r.items;next=r.next;network=r.network}catch(e){error=(e as Error).message}finally{loaded=true}}
 async function loadMore(){if(!next||more)return;more=true;try{const r=await getReels(next);const have=new Set(items.map(p=>p.id));items=[...items,...r.items.filter(p=>!have.has(p.id))];next=r.next}catch(e){error=(e as Error).message}finally{more=false}}
 onMount(()=>{void load()});
 // Each reel watches whether it is on screen: in view it plays (and counts as seen), out of view it stops. One of the last two
 // in view asks for the next page.
 function reel(node:HTMLElement,arg:{post:Post;index:number}){
  let {post,index}=arg;
  const video=node.querySelector('video');
  const io=new IntersectionObserver(([e])=>{
   if(!video)return;
   if(e.isIntersecting&&e.intersectionRatio>=0.6){video.muted=muted;void video.play().then(()=>{paused[post.id]=false}).catch(()=>{paused[post.id]=true});markSeen(post);if(index>=items.length-2)void loadMore()}
   else if(!video.paused)video.pause();
  },{threshold:[0,0.6]});
  io.observe(node);
  return {update(a:{post:Post;index:number}){post=a.post;index=a.index},destroy(){io.disconnect()}};
 }
 function toggle(e:MouseEvent,p:Post){const v=(e.currentTarget as HTMLElement).querySelector('video');if(!v)return;if(v.paused){void v.play();paused[p.id]=false}else{v.pause();paused[p.id]=true}}
 function sound(e:MouseEvent){e.stopPropagation();muted=!muted;for(const v of document.querySelectorAll<HTMLVideoElement>('video[data-reel]'))v.muted=muted}
</script>
<div class="mx-auto max-w-md">
 {#if error&&!items.length}<div class="grid justify-items-center gap-2 py-16 text-center"><p class="font-medium">{error}</p><Button variant="outline" onclick={load}>Try again</Button></div>
 {:else if !loaded}<p class="label py-16 text-center">Loading reels…</p>
 {:else if !items.length}
  <div class="grid justify-items-center gap-3 py-16 text-center">
   <span class="grid size-16 place-items-center rounded-full border"><Clapperboard class="size-7"/></span>
   <p class="text-lg font-semibold">No reels yet</p>
   <p class="label max-w-sm">{network?'Reels your customers and suppliers on AnnexOne post show here, newest first.':'Reels show here from your customers and suppliers on AnnexOne: a customer joins your network when their record has their AnnexOne username, or a GSTIN they confirmed.'}</p>
   <Button href="/profile"><Clapperboard data-icon="inline-start"/>Post a reel from your profile</Button>
  </div>
 {:else}
  <div class="reels snap-y snap-mandatory overflow-y-auto overscroll-contain rounded-xl" aria-label="Reels">
   {#each items as p,i (p.id)}
    <section class="grid h-full snap-start snap-always place-items-center py-1.5" use:reel={{post:p,index:i}} aria-label={`Reel of ${p.company??'a business'}`}>
     <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
     <div class="relative aspect-[9/16] h-full max-w-full overflow-hidden rounded-xl bg-black" onclick={e=>toggle(e,p)}>
      <!-- svelte-ignore a11y_media_has_caption -->
      <video data-reel src={mediaSrc(p)} poster={p.media[0]?.thumb?mediaSrc(p,0,true):undefined} class="size-full object-cover" loop playsinline muted preload={i<2?'auto':'metadata'}></video>
      {#if paused[p.id]}<span class="pointer-events-none absolute inset-0 grid place-items-center"><span class="grid size-16 place-items-center rounded-full bg-black/40"><Play class="size-8 fill-white text-white"/></span></span>{/if}
      <button type="button" class="absolute top-3 right-3 grid size-9 place-items-center rounded-full bg-black/45 text-white" aria-label={muted?'Turn sound on':'Turn sound off'} onclick={sound}>{#if muted}<VolumeX class="size-4"/>{:else}<Volume2 class="size-4"/>{/if}</button>
      <div class="pointer-events-none absolute inset-x-0 bottom-0 grid gap-2 bg-gradient-to-t from-black/75 via-black/30 to-transparent p-3 pt-16 text-white">
       <a href={p.mine?'/profile':`/profile/${p.tid}`} class="pointer-events-auto flex w-fit items-center gap-2" onclick={e=>e.stopPropagation()}><Avatar name={p.company??''} logo={p.logo} size={34}/><span class="min-w-0"><span class="block truncate text-sm font-semibold" translate="no">{p.company}</span><span class="block text-xs text-white/75">{p.mine?'Your reel · ':''}{ago(p.at)}</span></span></a>
       {#if p.caption}<p class="pointer-events-auto line-clamp-3 text-sm leading-snug break-words whitespace-pre-line" translate="no">{#each captionParts(p.caption) as part}{#if part.tag}<a class="font-semibold hover:underline" href={`/tags/${encodeURIComponent(part.tag)}`} onclick={e=>e.stopPropagation()}>{part.text}</a>{:else}{part.text}{/if}{/each}</p>{/if}
       {#if p.tags.filter(t=>!p.caption.toLowerCase().includes('#'+t)).length}<div class="pointer-events-auto flex flex-wrap gap-x-2 text-sm font-semibold" translate="no">{#each p.tags.filter(t=>!p.caption.toLowerCase().includes('#'+t)) as t}<a class="hover:underline" href={`/tags/${encodeURIComponent(t)}`} onclick={e=>e.stopPropagation()}>#{t}</a>{/each}</div>{/if}
      </div>
     </div>
    </section>
   {/each}
   {#if more}<p class="label py-6 text-center">Loading more reels…</p>{:else if !next}<p class="label py-6 text-center">You have seen every reel.</p>{/if}
   {#if error}<p class="text-destructive py-2 text-center text-sm" role="alert">{error}</p>{/if}
  </div>
 {/if}
</div>
<style>
 /* One reel fills the space under the header (and above the phone's tab bar). */
 .reels{height:calc(100dvh - 9.5rem);min-height:26rem}
 @media (max-width:1023px){.reels{height:calc(100dvh - var(--tabbar-h,4rem) - 5.25rem)}}
 .reels > section{height:100%}
</style>
