<script lang="ts">
 import { Grid3x3, Clapperboard, Plus, Hash, Play, Layers, X, Pencil, Lock, MessageCircle, UserPlus, Search, Gem, Ellipsis, Share2, Link2, UserRoundPlus, Ban, Globe, Trash2, CirclePlus, Eye, ChevronDown, ImagePlus, ExternalLink, Heart } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import FollowList from './FollowList.svelte';
 import Discover from './Discover.svelte';
 import ProfileEdit from './ProfileEdit.svelte';
 import Verified from './Verified.svelte';
 import { Button } from '$lib/components/ui/button';
 import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
 import * as Dialog from '$lib/components/ui/dialog';
 import Avatar from './Avatar.svelte';
 import Composer from './Composer.svelte';
 import PostViewer from './PostViewer.svelte';
 import { getProfile, mediaSrc, openStories, loadStories, follow, unfollow, followLabel, deletePost, profileProducts, profileContact, block, unblock, shareProfile, martUrl, ago, type Profile, type Post, type PostKind, type StoryRing, type MartProduct } from '$lib/posts.svelte';
 import { route, go } from '$lib/router.svelte';
 import { blankRecord, imageSrc } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // A business's AnnexMart profile, as on Instagram: its picture (ringed while a story is live), its name with the verified badge, its
 // counts, bio, link and top hashtags, and its posts, reels and products in tabs. Its own company has two buttons, New post / Reel and
 // Edit profile; a tap on its picture plays, adds or removes its story. Another business's shows Follow (Follow back) and Message, and
 // in its menu Share, Create customer (its details as a customer of this business, then its page) and Block. A private profile this
 // business may not see yet shows only who it is and its counts. tid: blank for one's own company. changes: the live-update count of
 // posts and follows, so the page loads again when one changes. ?tag=<tag> shows the posts with that hashtag.
 let {tid='',changes=0,store}:{tid?:string;changes?:number;store?:WorkspaceStore}=$props();
 let profile=$state<Profile|null>(null);let error=$state('');let tab=$state<'all'|'reel'|'products'>('all');let more=$state(false);
 let composing=$state<PostKind|null>(null);let open=$state<Post|null>(null);
 let listing=$state<'followers'|'following'|null>(null);let finding=$state(false);let editing=$state(false);let following=$state(false);
 let products=$state<MartProduct[]|null>(null);let removingStories=$state(false);let blocking=$state(false);let busy=$state('');
 async function toggleFollow(){if(!profile||following)return;following=true;try{const r=profile.relation.following?await unfollow(profile.company.id):await follow(profile.company.id);toast.success(r.message);await load()}catch(e){toast.error((e as Error).message)}finally{following=false}}
 let tag=$derived(route.query.get('tag')?.toLowerCase()??'');
 async function load(){error='';try{profile=await getProfile(tid||'me',{kind:tab==='all'||tab==='products'?'':tab,tag})}catch(e){error=(e as Error).message;profile=null}}
 $effect(()=>{void [tid,tab==='products'?'':tab,tag,changes];void load()});
 $effect(()=>{if(tab==='products'&&profile&&!profile.locked){const id=profile.mine?'me':profile.company.id;profileProducts(id).then(p=>products=p).catch(e=>{toast.error((e as Error).message);products=[]})}});
 async function loadMore(){if(!profile?.next)return;more=true;try{const p=await getProfile(tid||'me',{kind:tab==='all'?'':tab,tag,before:profile.next});profile.items=[...profile.items,...p.items];profile.next=p.next}catch(e){error=(e as Error).message}finally{more=false}}
 let ring=$derived<StoryRing|null>(profile?{...profile.company,mine:profile.mine,seen:profile.stories.every(s=>s.seen),latest:profile.stories.at(-1)?.at??'',stories:profile.stories}:null);
 const playStories=()=>{if(ring?.stories.length)openStories([ring],0)};
 function changed(p:Post|null){if(!profile||!open)return;if(p){const i=profile.items.findIndex(x=>x.id===p.id);if(i>=0)profile.items[i]=p}else{profile.items=profile.items.filter(x=>x.id!==open!.id)}void load()}
 const tabs:['all'|'reel'|'products',string,typeof Grid3x3][]=[['all','Posts',Grid3x3],['reel','Reels',Clapperboard],['products','Products',Gem]];
 const setTag=(t:string)=>go(`${route.path}${t?`?tag=${encodeURIComponent(t)}`:''}`);
 async function share(){if(!profile)return;try{const m=await shareProfile(profile.company.name,profile.company.slug);if(m)toast.success(m)}catch(e){toast.error((e as Error).message)}}
 async function copyLink(){if(!profile)return;try{await navigator.clipboard.writeText(martUrl(profile.company.slug));toast.success('Profile link copied')}catch{toast.error('The link could not be copied')}}
 // Its own stories: removing one takes it off for everyone now, before its 24 hours.
 async function removeStory(s:Post){busy=s.id;try{toast.success((await deletePost(s.id)).message);await load();void loadStories(true);if(!profile?.stories.length)removingStories=false}catch(e){toast.error((e as Error).message)}finally{busy=''}}
 // Create customer: this business's details (name, phone, email, address, GSTIN, its owner's username, which links its invoices on AES)
 // as a customer, then its page; one already made opens instead.
 async function makeCustomer(){if(!profile||!store)return;busy='customer';try{const c=await profileContact(profile.company.id);if(c.customerId){toast.info(`${c.name} is already your customer`);go(`/customers/${c.customerId}`);return}
  if(!c.phone){toast.error(`${c.name} has no phone number on AnnexOne: add the customer by hand`);go('/customers/new');return}
  const r=await store.create('customers',{...blankRecord('customers'),name:c.name,businessName:c.name,phones:[c.phone],email:c.email,address:[c.address,c.pincode].filter(Boolean).join(' - '),city:c.city,state:c.state,gstin:c.gstin,username:c.username,metals:[store.metal]});
  toast.success(`${c.name} is now your customer`);go(`/customers/${r.data.id}`)}catch(e){toast.error((e as Error).message)}finally{busy=''}}
 async function toggleBlock(){if(!profile)return;busy='block';try{const r=profile.blocked?await unblock(profile.company.id):await block(profile.company.id);toast.success(r.message);blocking=false;await load()}catch(e){toast.error((e as Error).message)}finally{busy=''}}
 const linkText=(u:string)=>u.replace(/^https?:\/\//,'').replace(/\/$/,'');
</script>
{#if error}<div class="mx-auto grid max-w-xl justify-items-center gap-2 py-16 text-center"><p class="text-lg font-semibold">{error}</p><Button variant="outline" href="/profile">Your profile</Button></div>
{:else if !profile}<p class="label">Loading profile…</p>
{:else}
 <div class="mx-auto max-w-4xl">
  <header class="flex flex-wrap items-center gap-5 border-b pb-6 sm:gap-10 sm:px-6">
   {#if profile.mine}
    <DropdownMenu.Root>
     <DropdownMenu.Trigger>{#snippet child({props})}<button {...props} type="button" class="rounded-full" aria-label="Your story"><Avatar name={profile!.company.name} logo={profile!.company.logo} size={112} ring={profile!.stories.length?(ring?.seen?'seen':'new'):'none'}/></button>{/snippet}</DropdownMenu.Trigger>
     <DropdownMenu.Content align="start" class="w-48">
      {#if profile.stories.length}<DropdownMenu.Item onclick={playStories}><Eye/>View story</DropdownMenu.Item>{/if}
      {#if profile.canPost}<DropdownMenu.Item onclick={()=>composing='story'}><CirclePlus/>Add story</DropdownMenu.Item>
      {#if profile.stories.length}<DropdownMenu.Item variant="destructive" onclick={()=>removingStories=true}><Trash2/>Remove story</DropdownMenu.Item>{/if}{/if}
      {#if !profile.canPost&&!profile.stories.length}<p class="label px-2 py-1.5 text-xs">No story today.</p>{/if}
     </DropdownMenu.Content>
    </DropdownMenu.Root>
   {:else}
    <button type="button" class="rounded-full" aria-label={profile.stories.length?`Play the story of ${profile.company.name}`:profile.company.name} disabled={!profile.stories.length} onclick={playStories}>
     <Avatar name={profile.company.name} logo={profile.company.logo} size={112} ring={profile.stories.length?(ring?.seen?'seen':'new'):'none'}/>
    </button>
   {/if}
   <div class="grid min-w-0 flex-1 gap-3">
    <div class="flex flex-wrap items-center gap-3"><h1 class="flex min-w-0 items-center gap-1.5 truncate text-xl font-semibold" translate="no">{profile.company.name}{#if profile.company.verified}<Verified size={20}/>{/if}</h1>
     {#if profile.company.slug}<span class="label text-sm" translate="no">@{profile.company.slug}</span>{/if}
     {#if profile.private}<span class="label inline-flex items-center gap-1 text-xs" title="Private profile"><Lock class="size-3.5"/>Private</span>{/if}
    </div>
    <div class="flex flex-wrap items-center gap-2">
     {#if profile.mine}
      <DropdownMenu.Root>
       <DropdownMenu.Trigger>{#snippet child({props})}<Button {...props} size="sm" disabled={!profile!.canPost}><Plus data-icon="inline-start"/>New post / Reel<ChevronDown data-icon="inline-end"/></Button>{/snippet}</DropdownMenu.Trigger>
       <DropdownMenu.Content align="start" class="w-44"><DropdownMenu.Item onclick={()=>composing='image'}><ImagePlus/>New post</DropdownMenu.Item><DropdownMenu.Item onclick={()=>composing='reel'}><Clapperboard/>New reel</DropdownMenu.Item></DropdownMenu.Content>
      </DropdownMenu.Root>
      <Button size="sm" variant="outline" disabled={!profile.canPost} onclick={()=>editing=true}><Pencil data-icon="inline-start"/>Edit profile</Button>
     {:else if !profile.blocked}{#if profile.canFollow}<Button size="sm" variant={profile.relation.following?'outline':'default'} disabled={following} onclick={toggleFollow}>{#if !profile.relation.following}<UserPlus data-icon="inline-start"/>{/if}{followLabel(profile.relation)}</Button>{/if}<Button size="sm" variant="outline" href={`/chat/${profile.company.id}`}><MessageCircle data-icon="inline-start"/>Message</Button>{/if}
     <DropdownMenu.Root>
      <DropdownMenu.Trigger>{#snippet child({props})}<Button {...props} size="icon-sm" variant="ghost" aria-label="More"><Ellipsis/></Button>{/snippet}</DropdownMenu.Trigger>
      <DropdownMenu.Content align="start" class="w-56">
       {#if profile.company.slug}<DropdownMenu.Item onclick={share}><Share2/>Send profile link</DropdownMenu.Item><DropdownMenu.Item onclick={copyLink}><Link2/>Copy profile link</DropdownMenu.Item>
        {#if !profile.private}<DropdownMenu.Item onclick={()=>window.open(martUrl(profile!.company.slug),'_blank','noopener')}><Globe/>Public page</DropdownMenu.Item>{/if}{/if}
       {#if profile.mine}<DropdownMenu.Item onclick={()=>finding=true}><Search/>Find businesses</DropdownMenu.Item>
       {:else}
        {#if store&&!profile.blocked}<DropdownMenu.Separator/><DropdownMenu.Item disabled={busy==='customer'} onclick={makeCustomer}><UserRoundPlus/>Create customer</DropdownMenu.Item>{/if}
        {#if profile.canFollow}<DropdownMenu.Separator/><DropdownMenu.Item variant={profile.blocked?'default':'destructive'} onclick={()=>profile!.blocked?toggleBlock():blocking=true}><Ban/>{profile.blocked?'Unblock':'Block'}</DropdownMenu.Item>{/if}
       {/if}
      </DropdownMenu.Content>
     </DropdownMenu.Root>
    </div>
    <!-- Posts counts every tile of the grid, reels among them, as Instagram does. -->
    <ul class="flex flex-wrap gap-x-6 gap-y-1 text-sm"><li><b class="tabular-nums">{profile.posts+profile.reels}</b> {profile.posts+profile.reels===1?'post':'posts'}</li>
     <li><button type="button" class="hover:underline disabled:no-underline" disabled={profile.locked} onclick={()=>listing='followers'}><b class="tabular-nums">{profile.followers}</b> {profile.followers===1?'follower':'followers'}</button></li>
     <li><button type="button" class="hover:underline disabled:no-underline" disabled={profile.locked} onclick={()=>listing='following'}><b class="tabular-nums">{profile.following}</b> following</button></li>
     <li><b class="tabular-nums">{profile.reels}</b> {profile.reels===1?'reel':'reels'}</li>{#if profile.products}<li><b class="tabular-nums">{profile.products}</b> {profile.products===1?'product':'products'}</li>{/if}{#if profile.stories.length}<li><b class="tabular-nums">{profile.stories.length}</b> {profile.stories.length===1?'story':'stories'} today</li>{/if}</ul>
    {#if !profile.mine&&profile.relation.followsYou&&!profile.relation.following}<p class="label text-xs">Follows you</p>{/if}
    {#if profile.bio}<p class="max-w-prose text-sm whitespace-pre-line" translate="no">{profile.bio}</p>{/if}
    {#if profile.link}<a href={profile.link} target="_blank" rel="noopener nofollow" class="inline-flex max-w-full items-center gap-1 truncate text-sm font-medium text-blue-700 hover:underline" translate="no"><ExternalLink class="size-3.5 shrink-0"/>{linkText(profile.link)}</a>{/if}
    {#if profile.company.city}<p class="label" translate="no">{[profile.company.city,profile.company.state].filter(Boolean).join(', ')}</p>{/if}
    {#if profile.tags.length}<div class="flex flex-wrap gap-1.5">{#each profile.tags as t (t.tag)}<button type="button" class={['inline-flex items-center gap-0.5 rounded-full border px-2 py-0.5 text-xs',tag===t.tag?'border-foreground bg-foreground text-background':'hover:bg-muted']} onclick={()=>setTag(tag===t.tag?'':t.tag)}><Hash class="size-3"/><span translate="no">{t.tag}</span><span class="opacity-60">{t.n}</span></button>{/each}</div>{/if}
   </div>
  </header>
  {#if profile.blocked}<div class="grid justify-items-center gap-2 py-16 text-center"><span class="grid size-16 place-items-center rounded-full border"><Ban class="size-7"/></span><p class="text-lg font-semibold">You blocked {profile.company.name}</p><p class="label max-w-sm">Neither of you sees the other's posts, reels or stories, and they cannot message or follow you.</p><Button variant="outline" disabled={busy==='block'} onclick={toggleBlock}>Unblock</Button></div>
  {:else if profile.locked}<div class="grid justify-items-center gap-2 py-16 text-center"><span class="grid size-16 place-items-center rounded-full border"><Lock class="size-7"/></span><p class="text-lg font-semibold">This profile is private</p><p class="label max-w-sm">Follow {profile.company.name} to see its posts, reels and stories once it follows you back.</p></div>
  {:else}
  <nav class="flex justify-center gap-8 border-b text-sm" aria-label="Show">
   {#each tabs as [value,label,Icon] (value)}<button type="button" class={['-mb-px flex items-center gap-1.5 border-t-2 px-2 py-3 font-medium uppercase tracking-wide',tab===value?'border-foreground':'border-transparent text-muted-foreground hover:text-foreground']} aria-pressed={tab===value} onclick={()=>tab=value}><Icon class="size-4"/>{label}</button>{/each}
  </nav>
  {#if tab==='products'}
   {#if !products}<p class="label py-10 text-center">Loading products…</p>
   {:else}<ul class="mt-3 grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4">{#each products as p (p.id)}<li class="overflow-hidden rounded-lg border">
    <div class="aspect-square bg-muted">{#if p.images[0]}<img src={imageSrc(p.images[0],true)} alt={p.name} loading="lazy" class="size-full object-cover"/>{:else}<span class="grid size-full place-items-center"><Gem class="text-muted-foreground size-8"/></span>{/if}</div>
    <div class="grid gap-0.5 p-2.5"><span class="truncate text-sm font-medium" translate="no">{p.name}</span><span class="label truncate text-xs">{[p.category,p.metal,p.purity].filter(Boolean).join(' · ')}</span><span class={['text-xs font-medium',p.inStock?'text-emerald-700':'text-muted-foreground']}>{p.inStock?'In stock':'On order'}</span></div>
   </li>{:else}<li class="col-span-full py-16 text-center"><p class="font-medium">No products shown yet</p>{#if profile.mine}<p class="label mt-1">Open a product and tick “Show on my AnnexMart profile”.</p><Button class="mt-3" variant="outline" href="/products">Products</Button>{/if}</li>{/each}</ul>{/if}
  {:else}
  {#if tag}<div class="flex items-center gap-2 py-3"><span class="font-medium" translate="no">#{tag}</span><Button size="sm" variant="ghost" onclick={()=>setTag('')}><X data-icon="inline-start"/>All posts</Button><a class="label ml-auto hover:underline" href={`/tags/${encodeURIComponent(tag)}`}>#{tag} across AnnexMart</a></div>{/if}
  <ul class={['mt-1 grid gap-1',tab==='reel'?'grid-cols-3 sm:grid-cols-4':'grid-cols-3']}>
   {#each profile.items as p (p.id)}<li>
    <button type="button" class={['group relative block w-full overflow-hidden bg-muted',p.kind==='reel'&&tab==='reel'?'aspect-[9/16]':'aspect-square']} onclick={()=>open=p} aria-label={p.caption||`${p.kind==='reel'?'Reel':'Post'} ${p.id.slice(0,6)}`}>
     {#if p.media[0]?.video&&!p.media[0].thumb}<video src={`${mediaSrc(p)}#t=0.5`} class="size-full object-cover" muted playsinline preload="metadata"></video>
     {:else}<img src={mediaSrc(p,0,true)} alt="" loading="lazy" class="size-full object-cover transition group-hover:scale-[1.02]"/>{/if}
     <span class="absolute top-1.5 right-1.5 text-white drop-shadow">{#if p.kind==='reel'}<Play class="size-5 fill-white"/>{:else if p.media.length>1}<Layers class="size-5"/>{/if}</span>
     <span class="absolute bottom-1.5 left-1.5 flex gap-2 text-xs font-medium text-white drop-shadow">{#if p.likes}<span class="flex items-center gap-0.5"><Heart class="size-3 fill-white"/>{p.likes}</span>{/if}{#if p.mine&&p.views}<span>{p.views} seen</span>{/if}</span>
    </button>
   </li>{:else}<li class="col-span-full py-16 text-center">
    <p class="font-medium">{tag?`No ${tab==='reel'?'reels':'posts'} with #${tag}`:tab==='reel'?'No reels yet':'No posts yet'}</p>
    {#if profile.canPost&&!tag}<p class="label mt-1">Share your new designs: businesses on AnnexMart see them here and in their feeds.</p><Button class="mt-3" onclick={()=>composing=tab==='reel'?'reel':'image'}><Plus data-icon="inline-start"/>{tab==='reel'?'New reel':'New post'}</Button>{/if}
   </li>{/each}
  </ul>
  {#if profile.next}<div class="grid justify-items-center py-4"><Button variant="outline" disabled={more} onclick={loadMore}>{more?'Loading…':'Show more'}</Button></div>{/if}
  {/if}
  {/if}
 </div>
 {#if listing}<FollowList tid={profile.mine?'me':profile.company.id} list={listing} mine={profile.mine} canFollow={profile.canFollow} close={()=>{listing=null;void load()}}/>{/if}
 {#if editing}<ProfileEdit bio={profile.bio} link={profile.link??''} private={profile.private} close={()=>editing=false} done={(bio,isPrivate,link)=>{editing=false;if(profile){profile.bio=bio;profile.private=isPrivate;profile.link=link}}}/>{/if}
 {#if open}<PostViewer post={open} company={profile.company} close={()=>open=null} {changed}/>{/if}
 <Dialog.Root bind:open={removingStories}><Dialog.Content class="sm:max-w-md">
  <Dialog.Header><Dialog.Title>Remove story</Dialog.Title><Dialog.Description>A story removed goes for everyone at once, before its 24 hours.</Dialog.Description></Dialog.Header>
  <ul class="grid gap-2">{#each profile.stories as s,i (s.id)}<li class="flex items-center gap-3"><span class="size-12 shrink-0 overflow-hidden rounded bg-muted">{#if s.media[0]?.thumb||!s.media[0]?.video}<img src={mediaSrc(s,0,true)} alt="" class="size-full object-cover"/>{/if}</span><span class="min-w-0 flex-1 text-sm">Story {i+1}{s.parts&&s.parts>1?` · part ${s.part} of ${s.parts}`:''}<span class="label block">{ago(s.at)}</span></span><Button size="sm" variant="destructive" disabled={busy===s.id} onclick={()=>removeStory(s)}><Trash2 data-icon="inline-start"/>{busy===s.id?'Removing…':'Remove'}</Button></li>{/each}</ul>
 </Dialog.Content></Dialog.Root>
 <Dialog.Root bind:open={blocking}><Dialog.Content class="sm:max-w-sm">
  <Dialog.Header><Dialog.Title>Block {profile.company.name}?</Dialog.Title><Dialog.Description>They will not see your profile, posts, reels or stories, or be able to follow or message you; you will not see theirs. Follows between you end. They are not told.</Dialog.Description></Dialog.Header>
  <Dialog.Footer><Button variant="ghost" onclick={()=>blocking=false}>Cancel</Button><Button variant="destructive" disabled={busy==='block'} onclick={toggleBlock}><Ban data-icon="inline-start"/>Block</Button></Dialog.Footer>
 </Dialog.Content></Dialog.Root>
{/if}
{#if finding}<Discover close={()=>{finding=false;void load()}} canFollow={profile?.canFollow??true}/>{/if}
{#if composing}<Composer kind={composing} close={()=>composing=null} done={()=>{composing=null;void load();void loadStories(true)}}/>{/if}
