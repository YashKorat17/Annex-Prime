<script lang="ts">
 import { Grid3x3, Clapperboard, Plus, Hash, Play, Layers, X, Pencil, Lock, MessageCircle, UserPlus, Search } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import FollowList from './FollowList.svelte';
 import Discover from './Discover.svelte';
 import ProfileEdit from './ProfileEdit.svelte';
 import { Button } from '$lib/components/ui/button';
 import Avatar from './Avatar.svelte';
 import Composer from './Composer.svelte';
 import PostViewer from './PostViewer.svelte';
 import { getProfile, mediaSrc, openStories, loadStories, follow, unfollow, followLabel, type Profile, type Post, type PostKind, type StoryRing } from '$lib/posts.svelte';
 import { route, go } from '$lib/router.svelte';
 // A business's profile, as on Instagram: its picture (ringed while a story is live; a tap plays it), its counts and top hashtags,
 // and its posts and reels in a grid, newest first. Its own company posts from here; ?tag=<tag> shows the posts with that hashtag.
 // tid: blank for one's own company. changes: the live-update count of posts and follows, so the page loads again when one changes.
 // Another business's shows Follow (Follow back when it follows this one) and Message; a private one this business may not see yet
 // shows only who it is and its counts.
 let {tid='',changes=0}:{tid?:string;changes?:number}=$props();
 let profile=$state<Profile|null>(null);let error=$state('');let tab=$state<'all'|'image'|'reel'>('all');let more=$state(false);
 let composing=$state<PostKind|null>(null);let open=$state<Post|null>(null);
 let listing=$state<'followers'|'following'|null>(null);let finding=$state(false);let editing=$state(false);let following=$state(false);
 async function toggleFollow(){if(!profile||following)return;following=true;try{const r=profile.relation.following?await unfollow(profile.company.id):await follow(profile.company.id);toast.success(r.message);await load()}catch(e){toast.error((e as Error).message)}finally{following=false}}
 let tag=$derived(route.query.get('tag')?.toLowerCase()??'');
 async function load(){error='';try{profile=await getProfile(tid||'me',{kind:tab==='all'?'':tab,tag})}catch(e){error=(e as Error).message;profile=null}}
 $effect(()=>{void [tid,tab,tag,changes];void load()});
 async function loadMore(){if(!profile?.next)return;more=true;try{const p=await getProfile(tid||'me',{kind:tab==='all'?'':tab,tag,before:profile.next});profile.items=[...profile.items,...p.items];profile.next=p.next}catch(e){error=(e as Error).message}finally{more=false}}
 let ring=$derived<StoryRing|null>(profile?{...profile.company,mine:profile.mine,seen:profile.stories.every(s=>s.seen),latest:profile.stories.at(-1)?.at??'',stories:profile.stories}:null);
 const playStories=()=>{if(ring?.stories.length)openStories([ring],0)};
 function changed(p:Post|null){if(!profile||!open)return;if(p){const i=profile.items.findIndex(x=>x.id===p.id);if(i>=0)profile.items[i]=p}else{profile.items=profile.items.filter(x=>x.id!==open!.id)}void load()}
 const tabs:['all'|'reel',string,typeof Grid3x3][]=[['all','Posts',Grid3x3],['reel','Reels',Clapperboard]];
 const setTag=(t:string)=>go(`${route.path}${t?`?tag=${encodeURIComponent(t)}`:''}`);
</script>
{#if error}<div class="mx-auto grid max-w-xl justify-items-center gap-2 py-16 text-center"><p class="text-lg font-semibold">{error}</p><Button variant="outline" href="/profile">Your profile</Button></div>
{:else if !profile}<p class="label">Loading profile…</p>
{:else}
 <div class="mx-auto max-w-4xl">
  <header class="flex flex-wrap items-center gap-5 border-b pb-6 sm:gap-10 sm:px-6">
   <button type="button" class="rounded-full" aria-label={profile.stories.length?`Play the story of ${profile.company.name}`:profile.company.name} disabled={!profile.stories.length} onclick={playStories}>
    <Avatar name={profile.company.name} logo={profile.company.logo} size={112} ring={profile.stories.length?(ring?.seen?'seen':'new'):'none'}/>
   </button>
   <div class="grid min-w-0 flex-1 gap-3">
    <div class="flex flex-wrap items-center gap-3"><h1 class="truncate text-xl font-semibold" translate="no">{profile.company.name}</h1>
     {#if profile.private}<span class="label inline-flex items-center gap-1 text-xs" title="Private profile"><Lock class="size-3.5"/>Private</span>{/if}
     {#if profile.mine}<Button size="sm" variant="outline" disabled={!profile.canPost} onclick={()=>editing=true}><Pencil data-icon="inline-start"/>Edit profile</Button><Button size="sm" variant="ghost" onclick={()=>finding=true}><Search data-icon="inline-start"/>Find businesses</Button>
     {:else}{#if profile.canFollow}<Button size="sm" variant={profile.relation.following?'outline':'default'} disabled={following} onclick={toggleFollow}>{#if !profile.relation.following}<UserPlus data-icon="inline-start"/>{/if}{followLabel(profile.relation)}</Button>{/if}<Button size="sm" variant="outline" href={`/chat/${profile.company.id}`}><MessageCircle data-icon="inline-start"/>Message</Button>{/if}
     {#if profile.canPost}<Button size="sm" onclick={()=>composing='image'}><Plus data-icon="inline-start"/>New post</Button><Button size="sm" variant="outline" onclick={()=>composing='reel'}><Clapperboard data-icon="inline-start"/>Reel</Button><Button size="sm" variant="outline" onclick={()=>composing='story'}>Add story</Button>{/if}
    </div>
    <!-- Posts counts every tile of the grid, reels among them, as Instagram does. -->
    <ul class="flex flex-wrap gap-x-6 gap-y-1 text-sm"><li><b class="tabular-nums">{profile.posts+profile.reels}</b> {profile.posts+profile.reels===1?'post':'posts'}</li>
     <li><button type="button" class="hover:underline disabled:no-underline" disabled={profile.locked} onclick={()=>listing='followers'}><b class="tabular-nums">{profile.followers}</b> {profile.followers===1?'follower':'followers'}</button></li>
     <li><button type="button" class="hover:underline disabled:no-underline" disabled={profile.locked} onclick={()=>listing='following'}><b class="tabular-nums">{profile.following}</b> following</button></li>
     <li><b class="tabular-nums">{profile.reels}</b> {profile.reels===1?'reel':'reels'}</li>{#if profile.stories.length}<li><b class="tabular-nums">{profile.stories.length}</b> {profile.stories.length===1?'story':'stories'} today</li>{/if}</ul>
    {#if !profile.mine&&profile.relation.followsYou&&!profile.relation.following}<p class="label text-xs">Follows you</p>{/if}
    {#if profile.bio}<p class="max-w-prose text-sm whitespace-pre-line" translate="no">{profile.bio}</p>{/if}
    {#if profile.company.city}<p class="label" translate="no">{[profile.company.city,profile.company.state].filter(Boolean).join(', ')}</p>{/if}
    {#if profile.tags.length}<div class="flex flex-wrap gap-1.5">{#each profile.tags as t (t.tag)}<button type="button" class={['inline-flex items-center gap-0.5 rounded-full border px-2 py-0.5 text-xs',tag===t.tag?'border-foreground bg-foreground text-background':'hover:bg-muted']} onclick={()=>setTag(tag===t.tag?'':t.tag)}><Hash class="size-3"/><span translate="no">{t.tag}</span><span class="opacity-60">{t.n}</span></button>{/each}</div>{/if}
   </div>
  </header>
  {#if profile.locked}<div class="grid justify-items-center gap-2 py-16 text-center"><span class="grid size-16 place-items-center rounded-full border"><Lock class="size-7"/></span><p class="text-lg font-semibold">This profile is private</p><p class="label max-w-sm">Follow {profile.company.name} to see its posts, reels and stories once it follows you back.</p></div>
  {:else}
  <nav class="flex justify-center gap-8 border-b text-sm" aria-label="Show">
   {#each tabs as [value,label,Icon] (value)}<button type="button" class={['-mb-px flex items-center gap-1.5 border-t-2 px-2 py-3 font-medium uppercase tracking-wide',tab===value?'border-foreground':'border-transparent text-muted-foreground hover:text-foreground']} aria-pressed={tab===value} onclick={()=>tab=value}><Icon class="size-4"/>{label}</button>{/each}
  </nav>
  {#if tag}<div class="flex items-center gap-2 py-3"><span class="font-medium" translate="no">#{tag}</span><Button size="sm" variant="ghost" onclick={()=>setTag('')}><X data-icon="inline-start"/>All posts</Button><a class="label ml-auto hover:underline" href={`/tags/${encodeURIComponent(tag)}`}>#{tag} across AnnexOne</a></div>{/if}
  <ul class={['mt-1 grid gap-1',tab==='reel'?'grid-cols-3 sm:grid-cols-4':'grid-cols-3']}>
   {#each profile.items as p (p.id)}<li>
    <button type="button" class={['group relative block w-full overflow-hidden bg-muted',p.kind==='reel'&&tab==='reel'?'aspect-[9/16]':'aspect-square']} onclick={()=>open=p} aria-label={p.caption||`${p.kind==='reel'?'Reel':'Post'} ${p.id.slice(0,6)}`}>
     {#if p.media[0]?.video&&!p.media[0].thumb}<video src={`${mediaSrc(p)}#t=0.5`} class="size-full object-cover" muted playsinline preload="metadata"></video>
     {:else}<img src={mediaSrc(p,0,true)} alt="" loading="lazy" class="size-full object-cover transition group-hover:scale-[1.02]"/>{/if}
     <span class="absolute top-1.5 right-1.5 text-white drop-shadow">{#if p.kind==='reel'}<Play class="size-5 fill-white"/>{:else if p.media.length>1}<Layers class="size-5"/>{/if}</span>
     {#if p.mine&&p.views}<span class="absolute bottom-1.5 left-1.5 text-xs font-medium text-white drop-shadow">{p.views} seen</span>{/if}
    </button>
   </li>{:else}<li class="col-span-full py-16 text-center">
    <p class="font-medium">{tag?`No ${tab==='reel'?'reels':'posts'} with #${tag}`:tab==='reel'?'No reels yet':'No posts yet'}</p>
    {#if profile.canPost&&!tag}<p class="label mt-1">Share your new designs: businesses on AnnexOne see them here and in their feeds.</p><Button class="mt-3" onclick={()=>composing=tab==='reel'?'reel':'image'}><Plus data-icon="inline-start"/>{tab==='reel'?'New reel':'New post'}</Button>{/if}
   </li>{/each}
  </ul>
  {#if profile.next}<div class="grid justify-items-center py-4"><Button variant="outline" disabled={more} onclick={loadMore}>{more?'Loading…':'Show more'}</Button></div>{/if}
  {/if}
 </div>
 {#if listing}<FollowList tid={profile.mine?'me':profile.company.id} list={listing} mine={profile.mine} canFollow={profile.canFollow} close={()=>{listing=null;void load()}}/>{/if}
 {#if editing}<ProfileEdit bio={profile.bio} private={profile.private} close={()=>editing=false} done={(bio,isPrivate)=>{editing=false;if(profile){profile.bio=bio;profile.private=isPrivate}}}/>{/if}
 {#if open}<PostViewer post={open} company={profile.company} close={()=>open=null} {changed}/>{/if}
{/if}
{#if finding}<Discover close={()=>{finding=false;void load()}} canFollow={profile?.canFollow??true}/>{/if}
{#if composing}<Composer kind={composing} close={()=>composing=null} done={()=>{composing=null;void load();void loadStories(true)}}/>{/if}
