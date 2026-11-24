<script lang="ts">
 import { onMount } from 'svelte';
 import { Clapperboard, Play, Volume2, VolumeX, Send, UserPlus, Check, Search } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import Avatar from './Avatar.svelte';
 import Discover from './Discover.svelte';
 import ShareDialog from '$lib/components/chat/ShareDialog.svelte';
 import { getReels, mediaSrc, ago, captionParts, markSeen, watched, follow, followLabel, type Post } from '$lib/posts.svelte';
 import { route } from '$lib/router.svelte';
 // Reels, one a screen as on Instagram, ranked for this business (backend reels.go): the businesses it follows and its customers
 // and suppliers first, then reels of its state and city, what its people love to watch, what is trending and watched whole.
 // A few load first (the API sends six) and the next ones as the person nears the end. The reel in view plays, muted until sound
 // is turned on; a tap pauses or plays it. Leaving a reel tells the API how long it was watched, which ranks it and teaches the
 // business's taste. ?r=<reel> opens on a reel sent in a message.
 let {canFollow=true}:{canFollow?:boolean}=$props();
 let items=$state<Post[]>([]);let next=$state('');let network=$state(0);let error=$state('');let loaded=$state(false);let more=$state(false);
 let muted=$state(true);let paused=$state<Record<string,boolean>>({});let sharing=$state<Post|null>(null);let finding=$state(false);
 async function load(){error='';try{const r=await getReels(undefined,route.query.get('r')??undefined);items=r.items;next=r.next;network=r.network}catch(e){error=(e as Error).message}finally{loaded=true}}
 async function loadMore(){if(!next||more)return;more=true;try{const r=await getReels(next);const have=new Set(items.map(p=>p.id));items=[...items,...r.items.filter(p=>!have.has(p.id))];next=r.next}catch(e){error=(e as Error).message}finally{more=false}}
 onMount(()=>{void load();return()=>{for(const id of Object.keys(watching))leave(id)}});
 // Watch time of each reel on screen: from when it started playing, a loop counted as a whole view.
 const watching:Record<string,{since:number;total:number;whole:boolean}>={};
 function leave(id:string){const w=watching[id];if(!w)return;if(w.since)w.total+=(performance.now()-w.since)/1000;delete watching[id];const p=items.find(x=>x.id===id);if(p&&!p.mine&&(w.total>=1||w.whole))watched(id,w.total,w.whole)}
 // Each reel watches whether it is on screen: in view it plays (and counts as seen), out of view it stops. One of the last two
 // in view asks for the next page.
 function reel(node:HTMLElement,arg:{post:Post;index:number}){
  let {post,index}=arg;
  const video=node.querySelector('video');
  video?.addEventListener('timeupdate',()=>{const w=watching[post.id];if(w&&video.duration&&video.currentTime>=video.duration-0.35)w.whole=true});
  const io=new IntersectionObserver(([e])=>{
   if(!video)return;
   if(e.isIntersecting&&e.intersectionRatio>=0.6){video.muted=muted;void video.play().then(()=>{paused[post.id]=false}).catch(()=>{paused[post.id]=true});markSeen(post);watching[post.id]??={since:performance.now(),total:0,whole:false};if(index>=items.length-2)void loadMore()}
   else{if(!video.paused)video.pause();leave(post.id)}
  },{threshold:[0,0.6]});
  io.observe(node);
  return {update(a:{post:Post;index:number}){post=a.post;index=a.index},destroy(){io.disconnect();leave(post.id)}};
 }
 function toggle(e:MouseEvent,p:Post){const v=(e.currentTarget as HTMLElement).querySelector('video');if(!v)return;const w=watching[p.id];if(v.paused){void v.play();paused[p.id]=false;if(w)w.since=performance.now()}else{v.pause();paused[p.id]=true;if(w&&w.since){w.total+=(performance.now()-w.since)/1000;w.since=0}}}
 function sound(e:MouseEvent){e.stopPropagation();muted=!muted;for(const v of document.querySelectorAll<HTMLVideoElement>('video[data-reel]'))v.muted=muted}
 let busy=$state('');
 async function followOf(e:MouseEvent,p:Post){e.stopPropagation();if(busy)return;busy=p.tid;try{const r=await follow(p.tid);for(const x of items)if(x.tid===p.tid){x.following=r.data.following;x.followsYou=r.data.followsYou}toast.success(r.message)}catch(err){toast.error((err as Error).message)}finally{busy=''}}
</script>
<div class="mx-auto max-w-md">
 <div class="mb-2 flex items-center justify-end"><Button size="sm" variant="ghost" onclick={()=>finding=true}><Search data-icon="inline-start"/>Find businesses</Button></div>
 {#if error&&!items.length}<div class="grid justify-items-center gap-2 py-16 text-center"><p class="font-medium">{error}</p><Button variant="outline" onclick={load}>Try again</Button></div>
 {:else if !loaded}<p class="label py-16 text-center">Loading reels…</p>
 {:else if !items.length}
  <div class="grid justify-items-center gap-3 py-16 text-center">
   <span class="grid size-16 place-items-center rounded-full border"><Clapperboard class="size-7"/></span>
   <p class="text-lg font-semibold">No reels yet</p>
   <p class="label max-w-sm">{network?'Reels from the businesses you follow, your customers and suppliers, and businesses near you show here.':'Follow businesses to see their reels here: those near you, your customers and your suppliers on AnnexOne.'}</p>
   <div class="flex flex-wrap justify-center gap-2"><Button onclick={()=>finding=true}><UserPlus data-icon="inline-start"/>Find businesses</Button><Button variant="outline" href="/profile"><Clapperboard data-icon="inline-start"/>Post a reel</Button></div>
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
      <div class="absolute right-2 bottom-24 z-10 grid justify-items-center gap-4 text-white">
       <button type="button" class="grid justify-items-center gap-0.5 text-xs" aria-label="Send to a business" onclick={e=>{e.stopPropagation();sharing=p}}><span class="grid size-10 place-items-center rounded-full bg-black/40"><Send class="size-5"/></span>Send</button>
      </div>
      <div class="pointer-events-none absolute inset-x-0 bottom-0 grid gap-2 bg-gradient-to-t from-black/75 via-black/30 to-transparent p-3 pt-16 pr-14 text-white">
       <div class="flex items-center gap-2">
        <a href={p.mine?'/profile':`/profile/${p.tid}`} class="pointer-events-auto flex min-w-0 items-center gap-2" onclick={e=>e.stopPropagation()}><Avatar name={p.company??''} logo={p.logo} size={34}/><span class="min-w-0"><span class="block truncate text-sm font-semibold" translate="no">{p.company}</span><span class="block truncate text-xs text-white/75">{p.mine?'Your reel · ':''}{#if p.city}<span translate="no">{p.city}</span>{' · '}{/if}{ago(p.at)}</span></span></a>
        {#if !p.mine&&canFollow}<button type="button" class={['pointer-events-auto shrink-0 rounded-md border px-2.5 py-1 text-xs font-semibold',p.following?'border-white/40 bg-transparent':'border-white bg-white/10']} disabled={busy===p.tid||p.following} onclick={e=>followOf(e,p)}>{#if p.following}<Check class="mr-1 inline size-3"/>{/if}{followLabel(p)}</button>{/if}
       </div>
       {#if p.caption}<p class="pointer-events-auto line-clamp-3 text-sm leading-snug break-words whitespace-pre-line" translate="no">{#each captionParts(p.caption) as part}{#if part.tag}<a class="font-semibold hover:underline" href={`/tags/${encodeURIComponent(part.tag)}`} onclick={e=>e.stopPropagation()}>{part.text}</a>{:else}{part.text}{/if}{/each}</p>{/if}
       {#if p.tags.filter(t=>!p.caption.toLowerCase().includes('#'+t)).length}<div class="pointer-events-auto flex flex-wrap gap-x-2 text-sm font-semibold" translate="no">{#each p.tags.filter(t=>!p.caption.toLowerCase().includes('#'+t)) as t}<a class="hover:underline" href={`/tags/${encodeURIComponent(t)}`} onclick={e=>e.stopPropagation()}>#{t}</a>{/each}</div>{/if}
      </div>
     </div>
    </section>
   {/each}
   {#if more}<p class="label py-6 text-center">Loading more reels…</p>{:else if !next}<p class="label py-6 text-center">You are all caught up.</p>{/if}
   {#if error}<p class="text-destructive py-2 text-center text-sm" role="alert">{error}</p>{/if}
  </div>
 {/if}
</div>
{#if sharing}<ShareDialog post={sharing} close={()=>sharing=null}/>{/if}
{#if finding}<Discover close={()=>finding=false} {canFollow}/>{/if}
<style>
 /* One reel fills the space under the header and the Find row (and above the phone's tab bar). */
 .reels{height:calc(100dvh - 12rem);min-height:26rem}
 @media (max-width:1023px){.reels{height:calc(100dvh - var(--tabbar-h,4rem) - 7.75rem)}}
 .reels > section{height:100%}
</style>
