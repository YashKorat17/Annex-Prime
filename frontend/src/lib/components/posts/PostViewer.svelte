<script lang="ts">
 import { untrack } from 'svelte';
 import { ChevronLeft, ChevronRight, Eye, Pencil, Trash2, X, Heart } from '@lucide/svelte';
 import Verified from './Verified.svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import Avatar from './Avatar.svelte';
 import { mediaSrc, ago, captionParts, editPost, deletePost, getViews, markSeen, limits, toggleLike, type Post, type CompanyCard, type Viewer } from '$lib/posts.svelte';
 // One post or reel open: its photos one by one (a carousel) or its video, the caption with its hashtags, and for its own company
 // who saw it, a caption to change and Delete.
 let {post,company,close,changed}:{post:Post;company:CompanyCard;close:()=>void;changed:(p:Post|null)=>void}=$props();
 let at=$state(0);let editing=$state(false);let caption=$state('');let tags=$state('');let busy=$state(false);let seenBy=$state<Viewer[]|null>(null);let confirmDelete=$state(false);
 $effect(()=>{const p=post;untrack(()=>markSeen(p))});
 const startEdit=()=>{caption=post.caption;tags='';editing=true};
 async function save(e:SubmitEvent){e.preventDefault();busy=true;try{const r=await editPost(post.id,caption,tags);toast.success(r.message);editing=false;changed(r.data)}catch(err){toast.error((err as Error).message)}finally{busy=false}}
 async function remove(){busy=true;try{toast.success((await deletePost(post.id)).message);changed(null);close()}catch(err){toast.error((err as Error).message)}finally{busy=false}}
 async function views(){try{seenBy=(await getViews(post.id)).data}catch(err){toast.error((err as Error).message)}}
 let m=$derived(post.media[at]);
</script>
<Dialog.Root open onOpenChange={o=>{if(!o&&!busy)close()}}>
 <Dialog.Content class="max-h-[94dvh] gap-0 overflow-y-auto p-0 sm:max-w-4xl" showCloseButton={false}>
  <!-- Its own Close: the dialog's would be black on a black video. -->
  <button type="button" class="absolute top-2 right-2 z-10 grid size-8 place-items-center rounded-full bg-white/90 text-black shadow hover:bg-white" aria-label="Close" onclick={close}><X class="size-4"/></button>
  <Dialog.Title class="sr-only">{post.kind==='reel'?'Reel':'Post'} of {company.name}</Dialog.Title>
  <div class="grid md:grid-cols-[minmax(0,1.4fr)_minmax(18rem,1fr)]">
   <div class="relative grid place-items-center bg-black md:min-h-[32rem]">
    {#key `${post.id}/${at}`}
     {#if m?.video}<!-- svelte-ignore a11y_media_has_caption --><video src={mediaSrc(post,at)} poster={m.thumb?mediaSrc(post,at,true):undefined} class="max-h-[70dvh] w-full object-contain md:max-h-[85dvh]" controls autoplay playsinline loop></video>
     {:else if m}<img src={mediaSrc(post,at)} alt={post.caption||`Photo ${at+1} of ${post.media.length}`} class="max-h-[70dvh] w-full object-contain md:max-h-[85dvh]"/>{/if}
    {/key}
    {#if post.media.length>1}
     {#if at>0}<button type="button" class="absolute left-2 grid size-9 place-items-center rounded-full bg-white/80 text-black" aria-label="Previous photo" onclick={()=>at--}><ChevronLeft class="size-5"/></button>{/if}
     {#if at<post.media.length-1}<button type="button" class="absolute right-2 grid size-9 place-items-center rounded-full bg-white/80 text-black" aria-label="Next photo" onclick={()=>at++}><ChevronRight class="size-5"/></button>{/if}
     <div class="absolute bottom-3 flex gap-1">{#each post.media as _,i}<span class={['size-1.5 rounded-full',i===at?'bg-white':'bg-white/40']}></span>{/each}</div>
    {/if}
   </div>
   <div class="grid content-start gap-3 p-4">
    <a href={post.mine?'/profile':`/profile/${post.tid}`} onclick={close} class="flex items-center gap-2 border-b pb-3"><Avatar name={company.name} logo={company.logo} size={36}/><span class="min-w-0"><span class="flex items-center gap-1 truncate font-semibold" translate="no">{company.name}{#if company.verified}<Verified/>{/if}</span><span class="label block">{post.kind==='reel'?'Reel':'Post'} · {ago(post.at)}{post.editedAt?' · edited':''}{post.mine&&post.byName?` · by ${post.byName}`:''}</span></span></a>
    {#if editing}
     <form class="grid gap-2" onsubmit={save}>
      <Textarea bind:value={caption} rows={5} maxlength={limits.caption} disabled={busy}/>
      <Input bind:value={tags} placeholder="More hashtags" disabled={busy}/>
      <div class="flex gap-2"><Button type="submit" size="sm" disabled={busy}>{busy?'Saving…':'Save'}</Button><Button type="button" size="sm" variant="ghost" disabled={busy} onclick={()=>editing=false}>Cancel</Button></div>
     </form>
    {:else}
     {#if post.caption}<p class="text-sm leading-relaxed break-words whitespace-pre-line" translate="no">{#each captionParts(post.caption) as part}{#if part.tag}<a class="font-medium text-blue-700 hover:underline" href={`/tags/${encodeURIComponent(part.tag)}`} onclick={close}>{part.text}</a>{:else}{part.text}{/if}{/each}</p>{:else}<p class="label">No caption.</p>{/if}
     {#if post.tags.filter(t=>!post.caption.toLowerCase().includes('#'+t)).length}<div class="flex flex-wrap gap-1.5" translate="no">{#each post.tags.filter(t=>!post.caption.toLowerCase().includes('#'+t)) as t}<a class="text-sm font-medium text-blue-700 hover:underline" href={`/tags/${encodeURIComponent(t)}`} onclick={close}>#{t}</a>{/each}</div>{/if}
    {/if}
    <!-- Likes: one a business; a tap likes or takes it back. -->
    <div class="flex items-center gap-2 border-t pt-3"><Button size="sm" variant="ghost" aria-pressed={!!post.liked} onclick={()=>toggleLike(post).catch(e=>toast.error((e as Error).message))}><Heart data-icon="inline-start" class={post.liked?'fill-red-500 text-red-500':''}/>{post.liked?'Liked':'Like'}</Button><span class="label">{post.likes??0} like{post.likes===1?'':'s'}</span></div>
    {#if post.mine&&!editing}
     <div class="flex flex-wrap gap-2 border-t pt-3">
      <Button size="sm" variant="outline" onclick={views}><Eye data-icon="inline-start"/>Seen by {post.views??0}</Button>
      <Button size="sm" variant="ghost" onclick={startEdit}><Pencil data-icon="inline-start"/>Edit caption</Button>
      {#if confirmDelete}<Button size="sm" variant="destructive" disabled={busy} onclick={remove}>{busy?'Deleting…':'Delete for good'}</Button><Button size="sm" variant="ghost" onclick={()=>confirmDelete=false}>Keep</Button>
      {:else}<Button size="sm" variant="ghost" onclick={()=>confirmDelete=true}><Trash2 data-icon="inline-start"/>Delete</Button>{/if}
     </div>
     {#if seenBy}<ul class="grid gap-2">{#each seenBy as v}<li class="flex items-center gap-2"><Avatar name={v.company} logo={v.logo} size={28}/><span class="min-w-0 flex-1 truncate text-sm" translate="no">{v.company} · <span class="label">{v.name}</span></span><span class="label">{ago(v.at)}</span></li>{:else}<li class="label">Nobody from another business has opened it yet.</li>{/each}</ul>{/if}
    {/if}
   </div>
  </div>
 </Dialog.Content>
</Dialog.Root>
