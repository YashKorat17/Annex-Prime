<script lang="ts">
 import { Grid3x3, Clapperboard, Play, Layers, ArrowRight } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import * as Tabs from '$lib/components/ui/tabs';
 import PostViewer from './PostViewer.svelte';
 import { getProfile, loadStories, mediaSrc, profileOf, stories, type Post, type Profile } from '$lib/posts.svelte';
 // A customer's posts and reels, on their page, when they are a business of the network on AnnexOne and have posted any: a tab
 // for each, the latest few, and their profile for the rest. Nothing shows for a customer who is not on AnnexOne or posts nothing.
 let {customerId}:{customerId:string}=$props();
 const shown=8;
 let tid=$derived(profileOf(customerId));
 let profile=$state<Profile|null>(null);let tab=$state<'image'|'reel'>('image');let items=$state<Post[]>([]);let loading=$state(false);let open=$state<Post|null>(null);
 $effect(()=>{if(!stories.loaded)void loadStories()});
 // The profile's counts decide the tabs; each tab loads its own kind.
 $effect(()=>{const id=tid;profile=null;items=[];if(!id)return;
  void getProfile(id,{kind:'image'}).then(p=>{if(tid!==id)return;profile=p;if(p.posts){tab='image';items=p.items.slice(0,shown)}else if(p.reels)void pick('reel')}).catch(()=>{profile=null})});
 async function pick(k:'image'|'reel'){if(!tid)return;tab=k;loading=true;try{const p=await getProfile(tid,{kind:k});items=p.items.slice(0,shown)}catch{items=[]}finally{loading=false}}
 function changed(p:Post|null){if(p){const i=items.findIndex(x=>x.id===p.id);if(i>=0)items[i]=p}}
 let count=$derived(profile?(tab==='reel'?profile.reels:profile.posts):0);
</script>
{#if tid&&profile&&(profile.posts||profile.reels)}
 <section class="grid gap-3 rounded-xl border p-4 sm:p-5" aria-label="Posts and reels">
  <div class="flex flex-wrap items-center justify-between gap-2">
   <h3 class="font-semibold">Posts and reels on AnnexOne</h3>
   <Button size="sm" variant="ghost" href={`/profile/${tid}`}>Open their profile<ArrowRight data-icon="inline-end"/></Button>
  </div>
  <Tabs.Root value={tab} onValueChange={(v) => pick(v as 'image' | 'reel')}>
   <Tabs.List aria-label="Show">
    {#each [['image','Posts',profile.posts,Grid3x3],['reel','Reels',profile.reels,Clapperboard]] as const as [value,label,n,Icon] (value)}
     {#if n}<Tabs.Trigger {value}><Icon class="size-4"/>{label} <span class="tabular-nums opacity-70">{n}</span></Tabs.Trigger>{/if}
    {/each}
   </Tabs.List>
  </Tabs.Root>
  <ul class={['grid gap-1','grid-cols-4 sm:grid-cols-6 lg:grid-cols-8']} aria-busy={loading}>
   {#each items as p (p.id)}<li>
    <button type="button" class={['group relative block w-full overflow-hidden rounded-md bg-muted',tab==='reel'?'aspect-[9/16]':'aspect-square']} onclick={()=>open=p} aria-label={`${p.kind==='reel'?'Reel':'Post'} of ${profile.company.name}`}>
     {#if p.media[0]?.video&&!p.media[0].thumb}<video src={`${mediaSrc(p)}#t=0.5`} class="size-full object-cover" muted playsinline preload="metadata"></video>
     {:else}<img src={mediaSrc(p,0,true)} alt="" loading="lazy" class="size-full object-cover transition group-hover:scale-[1.02]"/>{/if}
     <span class="absolute top-1.5 right-1.5 text-white drop-shadow">{#if p.kind==='reel'}<Play class="size-4 fill-white"/>{:else if p.media.length>1}<Layers class="size-4"/>{/if}</span>
    </button>
   </li>{/each}
  </ul>
  {#if count>items.length}<a class="label justify-self-start hover:underline" href={`/profile/${tid}`}>See all {count} {tab==='reel'?'reels':'posts'} on their profile</a>{/if}
 </section>
 {#if open}<PostViewer post={open} company={profile.company} close={()=>open=null} {changed}/>{/if}
{/if}
