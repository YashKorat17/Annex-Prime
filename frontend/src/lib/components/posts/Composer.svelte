<script lang="ts">
 import { ImagePlus, Clapperboard, CircleFadingPlus, X, Hash } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import { publish, limits, isVideoFile, videoInfo, storyCount, type PostKind, type Post } from '$lib/posts.svelte';
 // New post, reel or story: the files (up to 10 photos for a post; one video of any length for a reel; up to 10 photos and videos
 // for a story, a video over a minute becoming one-minute parts), a caption (its #hashtags count) and more hashtags beside it.
 // Photos are shrunk before they go; a video goes as it is, up to 2 GB, in parts.
 let {kind:start='image',close,done}:{kind?:PostKind;close:()=>void;done:(p:Post)=>void}=$props();
 // svelte-ignore state_referenced_locally
 let kind=$state<PostKind>(start);
 let files=$state<File[]>([]);let caption=$state('');let tags=$state('');let busy=$state(false);let percent=$state(0);let error=$state('');
 let previews=$derived(files.map(f=>({url:URL.createObjectURL(f),video:isVideoFile(f),name:f.name})));
 // Each video's length, read as it is picked, so a story says how many parts it makes.
 let lengths=$state<Map<File,number>>(new Map());
 const asked=new Set<File>();
 $effect(()=>{for(const f of files)if(isVideoFile(f)&&!asked.has(f)){asked.add(f);void videoInfo(f).then(i=>{lengths=new Map(lengths).set(f,i.seconds)})}});
 let parts=$derived(kind==='story'?storyCount(files.map(f=>isVideoFile(f)?lengths.get(f)??0:0)):0);
 const clock=(s:number)=>`${Math.floor(s/60)}:${String(Math.round(s%60)).padStart(2,'0')}`;
 $effect(()=>{const list=previews;return()=>list.forEach(p=>URL.revokeObjectURL(p.url))});
 const kinds:[PostKind,string,typeof ImagePlus,string][]=[['image','Post',ImagePlus,'Up to 10 photos, shown on your profile'],['reel','Reel',Clapperboard,'One video of any length'],['story','Story',CircleFadingPlus,'Up to 10 photos and videos for 24 hours']];
 let accept=$derived(kind==='image'?'image/jpeg,image/png,image/webp':kind==='reel'?'video/mp4,video/quicktime,video/webm':'image/jpeg,image/png,image/webp,video/mp4,video/quicktime,video/webm');
 let most=$derived(kind==='image'?limits.photos:kind==='story'?limits.storyFiles:1);
 function pick(e:Event){const input=e.currentTarget as HTMLInputElement;const chosen=[...input.files??[]];input.value='';error='';
  const wrong=chosen.find(f=>kind==='image'?f.type.startsWith('video/'):kind==='reel'?!f.type.startsWith('video/'):false);
  if(wrong){error=kind==='image'?'A post takes photos; post a video as a reel or a story.':'A reel is a video.';return}
  files=most===1?chosen.slice(0,1):[...files,...chosen].slice(0,most);
  if(chosen.length+files.length>most&&most>1)error=kind==='story'?`A story takes up to ${most} photos and videos at once.`:`A post takes up to ${most} photos.`
  const big=files.find(f=>f.size>limits.videoBytes);if(big){files=files.filter(f=>f!==big);error=`${big.name} is over 2 GB.`}}
 const drop=(i:number)=>files=files.filter((_,j)=>j!==i);
 function setKind(k:PostKind){kind=k;files=files.filter(f=>k==='image'?!isVideoFile(f):k==='reel'?isVideoFile(f):true).slice(0,k==='image'?limits.photos:k==='story'?limits.storyFiles:1);error=''}
 // Hashtags found as they are typed, from the caption and the field beside it.
 let found=$derived([...new Set([...(caption.match(/#[\p{L}\p{M}\p{N}_]+/gu)??[]).map(t=>t.slice(1)),...tags.split(/[\s,#]+/)].map(t=>t.trim().toLowerCase()).filter(t=>/^[\p{L}\p{M}\p{N}_]{1,50}$/u.test(t)))].slice(0,30));
 async function share(e:SubmitEvent){e.preventDefault();if(!files.length){error=kind==='reel'?'Choose a video.':'Choose a photo'+(kind==='story'?' or video.':'.');return}
  busy=true;error='';percent=0;
  try{const r=await publish(kind,files,caption.trim(),tags,p=>percent=p);toast.success(r.message);done(r.data)}catch(err){error=(err as Error).message}finally{busy=false}}
</script>
<Dialog.Root open onOpenChange={o=>{if(!o&&!busy)close()}}>
 <Dialog.Content class="max-h-[92dvh] overflow-y-auto sm:max-w-lg">
  <Dialog.Header><Dialog.Title>New {kind==='image'?'post':kind}</Dialog.Title><Dialog.Description>{kind==='story'?'Your followers, customers and suppliers on AnnexOne see it on their overview for 24 hours.':'Businesses on AnnexOne see it on your profile and in their feeds.'}</Dialog.Description></Dialog.Header>
  <form class="grid gap-4" onsubmit={share}>
   <div class="grid grid-cols-3 gap-2" role="radiogroup" aria-label="What to post">{#each kinds as [k,label,Icon,about] (k)}
    <button type="button" role="radio" aria-checked={kind===k} title={about} disabled={busy} class={['grid justify-items-center gap-1 rounded-lg border px-2 py-2.5 text-sm',kind===k?'border-foreground bg-muted font-medium':'hover:bg-muted']} onclick={()=>setKind(k)}><Icon class="size-5"/>{label}</button>
   {/each}</div>
   {#if previews.length}
    <ul class={['grid gap-2',kind==='reel'?'grid-cols-1 justify-items-center':'grid-cols-3']}>{#each previews as p,i (p.url)}
     <li class={['relative overflow-hidden rounded-md border bg-muted',kind==='reel'?'aspect-[9/16] h-72':kind==='story'?'aspect-[9/16]':'aspect-square']}>
      {#if p.video&&lengths.get(files[i])}<span class="absolute bottom-1 left-1 z-10 rounded bg-black/60 px-1.5 text-xs text-white tabular-nums">{clock(lengths.get(files[i])??0)}{kind==='story'&&(lengths.get(files[i])??0)>limits.storyPart+0.5?` · ${Math.ceil(((lengths.get(files[i])??0)-0.5)/limits.storyPart)} parts`:''}</span>{/if}
      {#if p.video}<video src={p.url} class="size-full object-cover" muted playsinline controls></video>{:else}<img src={p.url} alt={p.name} class="size-full object-cover"/>{/if}
      <button type="button" class="absolute top-1 right-1 grid size-7 place-items-center rounded-full bg-black/60 text-white" aria-label={`Remove ${p.name}`} disabled={busy} onclick={()=>drop(i)}><X class="size-4"/></button>
     </li>{/each}</ul>
   {/if}
   {#if files.length<most}<label class="grid cursor-pointer justify-items-center gap-1 rounded-lg border border-dashed px-4 py-6 text-center hover:bg-muted">
    <span class="font-medium">{files.length?(kind==='story'?'Add more photos or videos':'Add more photos'):kind==='image'?'Choose photos':kind==='reel'?'Choose a video':'Choose photos or videos'}</span>
    <span class="label">{kind==='image'?`JPEG, PNG or WebP · up to ${limits.photos}`:kind==='reel'?'MP4, MOV or WebM · any length, up to 2 GB':`Up to ${limits.storyFiles} at once · a video over a minute becomes one-minute parts`}</span>
    <input type="file" class="sr-only" {accept} multiple={most>1} disabled={busy} onchange={pick}/>
   </label>{/if}
   <label class="grid gap-1.5"><span class="label">Caption</span><Textarea bind:value={caption} rows={3} maxlength={limits.caption} placeholder="Write a caption… #newarrivals #gold" disabled={busy}/><span class="label justify-self-end">{caption.length} / {limits.caption}</span></label>
   <label class="grid gap-1.5"><span class="label">More hashtags</span><Input bind:value={tags} placeholder="wedding, bridal, 22k" disabled={busy}/></label>
   {#if found.length}<div class="flex flex-wrap gap-1.5" translate="no">{#each found as t}<span class="inline-flex items-center gap-0.5 rounded-full bg-muted px-2 py-0.5 text-xs"><Hash class="size-3"/>{t}</span>{/each}</div>{/if}
   {#if kind==='story'&&parts>files.length}<p class="label">This becomes {parts} stories: each long video plays in one-minute parts, one after another.</p>{/if}
   {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
   {#if busy}<div class="grid gap-1"><div class="h-1.5 overflow-hidden rounded bg-muted"><div class="h-full bg-foreground transition-[width]" style:width={`${percent}%`}></div></div><span class="label">{percent<100?`Uploading… ${percent}%`:'Saving…'}</span></div>{/if}
   <Dialog.Footer><Button type="button" variant="ghost" disabled={busy} onclick={close}>Cancel</Button><Button type="submit" disabled={busy||!files.length}>{busy?'Sharing…':kind==='story'?'Add to story':'Share'}</Button></Dialog.Footer>
  </form>
 </Dialog.Content>
</Dialog.Root>
