<script lang="ts">
 import { tick } from 'svelte';
 import { ArrowLeft, ImagePlus, Send, Smile, Reply, Trash2, SmilePlus, X, SquarePen, Search, Play, Lock, Copy, Ellipsis, MessageCircle, UserRound, FileText } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import { Badge } from '$lib/components/ui/badge';
 import { Separator } from '$lib/components/ui/separator';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import { ScrollArea } from '$lib/components/ui/scroll-area';
 import * as Card from '$lib/components/ui/card';
 import * as Empty from '$lib/components/ui/empty';
 import * as Popover from '$lib/components/ui/popover';
 import * as Tooltip from '$lib/components/ui/tooltip';
 import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
 import * as ContextMenu from '$lib/components/ui/context-menu';
 import Discover from '$lib/components/posts/Discover.svelte';
 import BizAvatar from './BizAvatar.svelte';
 import Verified from '$lib/components/posts/Verified.svelte';
 import EmojiPicker from './EmojiPicker.svelte';
 import { ago } from '$lib/posts.svelte';
 import { listChats, getConversation, sendText, sendPhoto, markRead, react, unsend, photoSrc, fileSrc, preview, bigEmoji, loadUnread, type ChatSummary, type Conversation, type Message } from '$lib/chat.svelte';
 import { cn } from '$lib/utils';
 import { go } from '$lib/router.svelte';
 // Messages, as Instagram's, built from shadcn parts: the conversations on the left (on a phone, the list until one opens), the open
 // one on the right in a ScrollArea. A message is text with emoji (only emoji show large), a photo, or a post or reel sent on; each can
 // quote one it replies to, carry one reaction from each business (a Popover of emoji), and be unsent by its sender (a DropdownMenu
 // beside it, or a ContextMenu on right-click or a long press). The other business's read mark shows as Seen. changes: the live-update
 // count of messages, so both sides reload at once. me: this business, to find its own reaction.
 let {with:other='',changes=0,me=''}:{with?:string;changes?:number;me?:string}=$props();
 let chats=$state<ChatSummary[]|null>(null);let listError=$state('');let filter=$state('');let starting=$state(false);
 let conv=$state<Conversation|null>(null);let convError=$state('');let older=$state(false);
 let text=$state('');let replyTo=$state<Message|null>(null);let emoji=$state(false);let sending=$state(false);let reacting=$state('');
 let scroller=$state<HTMLElement|null>(null);let box=$state<HTMLTextAreaElement|null>(null);
 const readUpTo:Record<string,string>={};
 async function loadChats(){try{chats=await listChats();listError=''}catch(e){listError=(e as Error).message}}
 const toBottom=async(smooth=false)=>{await tick();scroller?.scrollTo({top:scroller.scrollHeight,behavior:smooth?'smooth':'auto'})};
 // The newest page, kept with the older pages already loaded.
 async function loadConv(fresh:boolean){if(!other)return;const tid=other;try{const c=await getConversation(tid);if(tid!==other)return;
  const near=!scroller||scroller.scrollHeight-scroller.scrollTop-scroller.clientHeight<160;
  if(!fresh&&conv&&conv.with.id===tid){const first=c.messages[0]?.at??'';const ids=new Set(c.messages.map(m=>m.id));c.messages=[...conv.messages.filter(m=>m.at<first&&!ids.has(m.id)),...c.messages];if(conv.next&&conv.messages.length>c.messages.length)c.next=conv.next}
  conv=c;convError='';
  if(fresh||near)await toBottom();
  // Read once for each new message of theirs: a read reloads both sides' pages, which must not read again.
  const theirs=c.messages.filter(m=>!m.mine).at(-1)?.at??'';
  if(theirs&&theirs>(readUpTo[tid]??'')&&document.visibilityState==='visible'){readUpTo[tid]=theirs;await markRead(tid);void loadUnread();const s=chats?.find(x=>x.with.id===tid);if(s)s.unread=0}
 }catch(e){convError=(e as Error).message;conv=null}}
 async function loadOlder(){if(!conv?.next||older||!scroller)return;older=true;const h=scroller.scrollHeight;try{const c=await getConversation(conv.with.id,conv.next);conv.messages=[...c.messages,...conv.messages];conv.next=c.next;await tick();scroller.scrollTop+=scroller.scrollHeight-h}catch(e){toast.error((e as Error).message)}finally{older=false}}
 $effect(()=>{void changes;void loadChats()});
 $effect(()=>{const tid=other;replyTo=null;text='';emoji=false;conv=null;convError='';if(tid)void loadConv(true)});
 // svelte-ignore state_referenced_locally
 let seenChanges=changes;
 $effect(()=>{if(changes!==seenChanges){seenChanges=changes;void loadConv(false)}});
 // Scrolling near the top of the ScrollArea's viewport loads the page before.
 $effect(()=>{const v=scroller;if(!v)return;const on=()=>{if(v.scrollTop<80)void loadOlder()};v.addEventListener('scroll',on,{passive:true});return()=>v.removeEventListener('scroll',on)});
 let shown=$derived((chats??[]).filter(c=>!filter.trim()||c.with.name.toLowerCase().includes(filter.trim().toLowerCase())));
 // The last of this business's messages the other one has read.
 let seenId=$derived.by(()=>{if(!conv?.seenAt)return '';const mine=conv.messages.filter(m=>m.mine&&!m.unsent&&m.at<=conv!.seenAt!);return mine.at(-1)?.id??''});
 const day=(at:string)=>new Date(at).toLocaleDateString('en-IN',{weekday:'short',day:'numeric',month:'short',year:new Date(at).getFullYear()===new Date().getFullYear()?undefined:'numeric'});
 const time=(at:string)=>new Date(at).toLocaleTimeString('en-IN',{hour:'numeric',minute:'2-digit'});
 const relation=(c:Conversation['with'])=>[c.following&&c.followsYou?'You follow each other':c.following?'You follow them':c.followsYou?'Follows you':'',c.network?'Customer or supplier':'',c.city??''].filter(Boolean).join(' · ');
 async function send(e?:Event){e?.preventDefault();const body=text.trim();if(!body||!other||sending)return;sending=true;
  try{const r=await sendText(other,body,replyTo?.id);text='';replyTo=null;emoji=false;if(conv)conv.messages=[...conv.messages,r.data];await toBottom(true);box?.focus();void loadChats()}catch(err){toast.error((err as Error).message)}finally{sending=false}}
 async function photo(e:Event){const input=e.currentTarget as HTMLInputElement;const file=input.files?.[0];input.value='';if(!file||!other)return;sending=true;
  try{const r=await sendPhoto(other,file,text.trim(),replyTo?.id);text='';replyTo=null;if(conv)conv.messages=[...conv.messages,r.data];await toBottom();void loadChats()}catch(err){toast.error((err as Error).message)}finally{sending=false}}
 function key(e:KeyboardEvent){if(e.key==='Enter'&&!e.shiftKey&&!e.isComposing){e.preventDefault();void send()}else if(e.key==='Escape')replyTo=null}
 function addEmoji(x:string){const el=box;if(!el){text+=x;return}const at=el.selectionStart??text.length,end=el.selectionEnd??at;text=text.slice(0,at)+x+text.slice(end);void tick().then(()=>{el.focus();el.selectionStart=el.selectionEnd=at+x.length})}
 async function reactTo(m:Message,x:string){reacting='';const next=m.reactions?.[me]===x?'':x;try{await react(m.id,next);void loadConv(false)}catch(e){toast.error((e as Error).message)}}
 async function remove(m:Message){try{await unsend(m.id);m.unsent=true;m.text='';m.photo=false;m.shared=undefined;void loadChats()}catch(e){toast.error((e as Error).message)}}
 const copy=(m:Message)=>navigator.clipboard?.writeText(m.text).then(()=>toast.success('Copied')).catch(()=>{});
 const reply=(m:Message)=>{replyTo=m;void tick().then(()=>box?.focus())};
 // Grows with the text, up to five lines.
 $effect(()=>{void text;if(box){box.style.height='auto';box.style.height=`${Math.min(box.scrollHeight,128)}px`}});
 const sharedHref=(m:Message)=>m.shared?.kind==='reel'?`/reels?r=${m.shared.id}`:`/profile/${m.shared?.tid}`;
</script>

{#snippet tip(label:string)}<Tooltip.Content>{label}</Tooltip.Content>{/snippet}

<Tooltip.Provider delayDuration={300}>
<Card.Root class="chat-shell mx-auto grid max-w-6xl gap-0 py-0 lg:grid-cols-[20rem_1fr]">
 <!-- The conversations -->
 <aside class={cn('min-h-0 flex-col border-r',other?'hidden lg:flex':'flex')} aria-label="Conversations">
  <div class="flex items-center gap-2 border-b px-4 py-3">
   <h2 class="flex-1 text-lg font-semibold">Messages</h2>
   <Tooltip.Root><Tooltip.Trigger>{#snippet child({props})}<Button {...props} size="icon" variant="ghost" aria-label="New message" onclick={()=>starting=true}><SquarePen/></Button>{/snippet}</Tooltip.Trigger>{@render tip('New message')}</Tooltip.Root>
  </div>
  <div class="px-3 pt-3 pb-1"><label class="relative block"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="h-9 pl-8" bind:value={filter} placeholder="Search conversations" aria-label="Search conversations"/></label></div>
  <ScrollArea class="min-h-0 flex-1">
   <ul class="grid gap-0.5 p-1.5">
    {#if listError}<li class="text-destructive p-3 text-sm">{listError}</li>
    {:else if !chats}{#each [1,2,3,4] as n (n)}<li class="flex items-center gap-3 px-2.5 py-2"><Skeleton class="size-10 rounded-full"/><div class="grid flex-1 gap-1.5"><Skeleton class="h-4 w-32"/><Skeleton class="h-3 w-44"/></div></li>{/each}
    {:else}{#each shown as c (c.with.id)}<li>
     <a href={`/chat/${c.with.id}`} aria-current={c.with.id===other?'page':undefined} class={cn('flex items-center gap-3 rounded-lg px-2.5 py-2 transition-colors',c.with.id===other?'bg-muted':'hover:bg-muted/60')}>
      <BizAvatar name={c.with.name} logo={c.with.logo} size="lg" dot={c.unread>0}/>
      <span class="min-w-0 flex-1"><span class={cn('block truncate',c.unread?'font-semibold':'font-medium')} translate="no">{c.with.name}</span>
       <span class={cn('block truncate text-sm',c.unread?'text-foreground font-semibold':'text-muted-foreground')}><span translate="no">{preview(c.last)}</span> · {ago(c.at)}</span></span>
      {#if c.unread}<Badge class="bg-sky-600 tabular-nums" aria-label={`${c.unread} unread`}>{c.unread>9?'9+':c.unread}</Badge>{/if}
     </a></li>
    {:else}<li><Empty.Root class="py-10"><Empty.Header><Empty.Media variant="icon"><MessageCircle/></Empty.Media><Empty.Title>{filter?'No conversation by that name':'No messages yet'}</Empty.Title>{#if !filter}<Empty.Description>Message a business you follow, a customer or a supplier.</Empty.Description>{/if}</Empty.Header>{#if !filter}<Empty.Content><Button size="sm" onclick={()=>starting=true}>New message</Button></Empty.Content>{/if}</Empty.Root></li>{/each}{/if}
   </ul>
  </ScrollArea>
 </aside>

 <!-- The open conversation -->
 <section class={cn('min-h-0 min-w-0 flex-col',other?'flex':'hidden lg:flex')} aria-label="Conversation">
  {#if !other}
   <Empty.Root class="flex-1"><Empty.Header><Empty.Media variant="icon"><Send/></Empty.Media><Empty.Title>Your messages</Empty.Title><Empty.Description>Send photos, reels and messages to businesses on AnnexOne.</Empty.Description></Empty.Header><Empty.Content><Button onclick={()=>starting=true}>Send a message</Button></Empty.Content></Empty.Root>
  {:else if convError}
   <Empty.Root class="flex-1"><Empty.Header><Empty.Media variant="icon"><Lock/></Empty.Media><Empty.Title>{convError}</Empty.Title></Empty.Header><Empty.Content><Button variant="outline" href="/chat">Back to messages</Button></Empty.Content></Empty.Root>
  {:else if !conv}
   <div class="flex items-center gap-3 border-b px-4 py-3"><Skeleton class="size-10 rounded-full"/><Skeleton class="h-4 w-40"/></div>
   <div class="grid flex-1 content-start gap-3 p-4">{#each [48,64,40,56] as w,i (i)}<Skeleton class={cn('h-9 rounded-2xl',i%2?'justify-self-end':'')} style={`width:${w}%`}/>{/each}</div>
  {:else}
   <header class="flex items-center gap-3 border-b px-3 py-2.5">
    <Button size="icon" variant="ghost" class="lg:hidden" href="/chat" aria-label="Back to messages"><ArrowLeft/></Button>
    <a href={`/profile/${conv.with.id}`} class="flex min-w-0 flex-1 items-center gap-3"><BizAvatar name={conv.with.name} logo={conv.with.logo} size="lg"/><span class="min-w-0"><span class="flex items-center gap-1 truncate font-semibold" translate="no">{conv.with.name}{#if conv.with.verified}<Verified size={14}/>{/if}</span><span class="text-muted-foreground block truncate text-xs">{relation(conv.with)||'View profile'}</span></span></a>
    <Tooltip.Root><Tooltip.Trigger>{#snippet child({props})}<Button {...props} size="icon" variant="ghost" href={`/profile/${conv?.with.id}`} aria-label="View profile"><UserRound/></Button>{/snippet}</Tooltip.Trigger>{@render tip('View profile')}</Tooltip.Root>
   </header>

   <ScrollArea class="min-h-0 flex-1" bind:viewportRef={scroller}>
    <div class="px-3 py-4">
     {#if conv.next}<p class="text-muted-foreground pb-3 text-center text-xs">{older?'Loading…':'Scroll up for earlier messages'}</p>
     {:else}<div class="grid justify-items-center gap-1 pb-6 text-center"><BizAvatar name={conv.with.name} logo={conv.with.logo} size="xl"/><p class="mt-1 font-semibold" translate="no">{conv.with.name}</p>{#if relation(conv.with)}<p class="text-muted-foreground text-xs">{relation(conv.with)}</p>{/if}<Button size="sm" variant="secondary" href={`/profile/${conv.with.id}`}>View profile</Button></div>{/if}
     {#each conv.messages as m,i (m.id)}
      {@const prev=conv.messages[i-1]}
      {@const big=!m.unsent&&m.kind==='text'&&bigEmoji(m.text)}
      {#if !prev||day(prev.at)!==day(m.at)}<div class="flex items-center gap-3 py-3"><Separator class="flex-1"/><span class="text-muted-foreground text-xs">{day(m.at)}</span><Separator class="flex-1"/></div>{/if}
      <div class={cn('group flex items-end gap-2',m.mine?'justify-end':'justify-start',prev&&prev.mine===m.mine&&day(prev.at)===day(m.at)?'mt-0.5':'mt-3')}>
       {#if !m.mine}<span class="w-6 shrink-0">{#if !conv.messages[i+1]||conv.messages[i+1].mine}<BizAvatar name={conv.with.name} logo={conv.with.logo} size="sm"/>{/if}</span>{/if}
       <div class={cn('grid max-w-[75%] gap-1',m.mine?'justify-items-end':'justify-items-start')}>
        {#if m.reply}<a href={`#m-${m.reply.id}`} class="text-muted-foreground max-w-full truncate rounded-xl border px-3 py-1 text-xs"><Reply class="mr-1 inline size-3"/>{m.reply.mine?'You':conv.with.name}: <span translate="no">{m.reply.text}</span></a>{/if}
        <ContextMenu.Root>
         <ContextMenu.Trigger disabled={m.unsent||!conv.canWrite}>
          <div id={`m-${m.id}`} title={`${m.byName?m.byName+' · ':''}${time(m.at)}`} class={cn('grid gap-1',m.mine?'justify-items-end':'justify-items-start')}>
           {#if m.unsent}<p class="text-muted-foreground rounded-2xl border border-dashed px-3 py-1.5 text-sm italic">{m.mine?'You unsent a message':'Message unsent'}</p>
           {:else}
            {#if m.photo}<a href={photoSrc(m)} target="_blank" rel="noopener"><img src={photoSrc(m,true)} alt="" loading="lazy" class="max-h-72 rounded-2xl border object-cover"/></a>{/if}
            {#if m.kind==='file'}<a href={fileSrc(m)} target="_blank" rel="noopener" class="hover:bg-muted flex max-w-64 items-center gap-2.5 rounded-2xl border px-3 py-2.5"><span class="grid size-9 shrink-0 place-items-center rounded-lg bg-red-500/10 text-red-700"><FileText class="size-5"/></span><span class="min-w-0"><span class="block truncate text-sm font-medium" translate="no">{m.fileName||'Document.pdf'}</span><span class="text-muted-foreground block text-xs">PDF · open</span></span></a>{/if}
            {#if m.shared}
             {#if m.shared.gone||m.shared.private||m.shared.expired}<p class="text-muted-foreground rounded-2xl border px-3 py-2 text-sm">{m.shared.gone?'This post was deleted':m.shared.expired?'This story has ended':`${m.shared.company}’s profile is private`}</p>
             {:else}<a href={sharedHref(m)} class="block w-52"><Card.Root size="sm" class="gap-0 overflow-hidden py-0">
              <div class="flex items-center gap-2 px-2.5 py-2"><BizAvatar name={m.shared.company} logo={m.shared.logo} size="sm"/><span class="truncate text-sm font-semibold" translate="no">{m.shared.company}</span></div>
              <div class="relative aspect-[4/5] bg-black">{#if m.shared.thumb}<img loading="lazy" decoding="async" src={`/api/posts/${m.shared.id}/media/0?size=thumb`} alt="" class="size-full object-cover"/>{:else if m.shared.video}<video src={`/api/posts/${m.shared.id}/media/0#t=0.5`} class="size-full object-cover" muted playsinline preload="metadata"></video>{:else}<img loading="lazy" decoding="async" src={`/api/posts/${m.shared.id}/media/0`} alt="" class="size-full object-cover"/>{/if}{#if m.shared.video}<Play class="absolute top-2 right-2 size-5 fill-white text-white drop-shadow"/>{/if}</div>
              {#if m.shared.caption}<p class="line-clamp-2 px-2.5 py-2 text-xs" translate="no">{m.shared.caption}</p>{/if}
             </Card.Root></a>{/if}
            {/if}
            {#if m.text}<p class={big?'text-4xl leading-tight':cn('rounded-2xl px-3 py-1.5 text-[15px] leading-snug break-words whitespace-pre-wrap',m.mine?'bg-sky-600 text-white':'bg-muted')} translate="no">{m.text}</p>{/if}
           {/if}
          </div>
         </ContextMenu.Trigger>
         <ContextMenu.Content class="w-48">
          <div class="flex justify-between px-1 py-1">{#each conv.reactions.slice(0,6) as x (x)}<button type="button" class={cn('hover:bg-muted grid size-7 place-items-center rounded-full text-lg',m.reactions?.[me]===x&&'bg-muted')} aria-label={`React ${x}`} onclick={()=>reactTo(m,x)}>{x}</button>{/each}</div>
          <ContextMenu.Separator/>
          <ContextMenu.Item onclick={()=>reply(m)}><Reply/>Reply</ContextMenu.Item>
          {#if m.text}<ContextMenu.Item onclick={()=>copy(m)}><Copy/>Copy text</ContextMenu.Item>{/if}
          {#if m.mine}<ContextMenu.Separator/><ContextMenu.Item variant="destructive" onclick={()=>remove(m)}><Trash2/>Unsend</ContextMenu.Item>{/if}
         </ContextMenu.Content>
        </ContextMenu.Root>
        {#if m.reactions&&Object.keys(m.reactions).length}<Badge variant="outline" class="bg-background -mt-2 h-6 px-1.5 text-sm shadow-xs">{Object.values(m.reactions).join('')}</Badge>{/if}
        {#if m.id===seenId}<span class="text-muted-foreground text-[11px]">Seen</span>{/if}
       </div>
       <!-- Beside the bubble: react, reply, more. -->
       {#if !m.unsent&&conv.canWrite}
        <div class={cn('flex items-center gap-0.5 self-center opacity-0 transition-opacity group-hover:opacity-100 focus-within:opacity-100 has-[[data-state=open]]:opacity-100 pointer-coarse:opacity-100',m.mine&&'order-first flex-row-reverse')}>
         <Popover.Root open={reacting===m.id} onOpenChange={o=>reacting=o?m.id:''}>
          <Popover.Trigger>{#snippet child({props})}<Button {...props} size="icon-sm" variant="ghost" class="size-7 rounded-full" aria-label="React"><SmilePlus/></Button>{/snippet}</Popover.Trigger>
          <Popover.Content side="top" class="w-auto rounded-full p-1"><div class="flex gap-0.5">{#each conv.reactions as x (x)}<button type="button" class={cn('grid size-8 place-items-center rounded-full text-xl transition hover:scale-125',m.reactions?.[me]===x&&'bg-muted')} aria-label={`React ${x}`} onclick={()=>reactTo(m,x)}>{x}</button>{/each}</div></Popover.Content>
         </Popover.Root>
         <Tooltip.Root><Tooltip.Trigger>{#snippet child({props})}<Button {...props} size="icon-sm" variant="ghost" class="size-7 rounded-full" aria-label="Reply" onclick={()=>reply(m)}><Reply/></Button>{/snippet}</Tooltip.Trigger>{@render tip('Reply')}</Tooltip.Root>
         <DropdownMenu.Root>
          <DropdownMenu.Trigger>{#snippet child({props})}<Button {...props} size="icon-sm" variant="ghost" class="size-7 rounded-full" aria-label="More"><Ellipsis/></Button>{/snippet}</DropdownMenu.Trigger>
          <DropdownMenu.Content align={m.mine?'end':'start'} class="w-40 *:justify-start">
           <DropdownMenu.Item onclick={()=>reply(m)}><Reply/>Reply</DropdownMenu.Item>
           {#if m.text}<DropdownMenu.Item onclick={()=>copy(m)}><Copy/>Copy text</DropdownMenu.Item>{/if}
           {#if m.mine}<DropdownMenu.Separator/><DropdownMenu.Item variant="destructive" onclick={()=>remove(m)}><Trash2/>Unsend</DropdownMenu.Item>{/if}
          </DropdownMenu.Content>
         </DropdownMenu.Root>
        </div>
       {/if}
      </div>
     {:else}<Empty.Root class="py-6"><Empty.Header><Empty.Title>Say hello to {conv.with.name} 👋</Empty.Title></Empty.Header></Empty.Root>{/each}
    </div>
   </ScrollArea>

   {#if conv.canWrite}
    <form class="border-t p-3" onsubmit={send}>
     {#if replyTo}<div class="bg-muted mb-2 flex items-center gap-2 rounded-lg px-3 py-1.5 text-sm"><Reply class="size-4 shrink-0"/><span class="min-w-0 flex-1 truncate">Replying to {replyTo.mine?'yourself':conv.with.name}: <span translate="no">{replyTo.text||preview(replyTo)}</span></span><Button type="button" size="icon-sm" variant="ghost" class="size-6" aria-label="Cancel the reply" onclick={()=>replyTo=null}><X/></Button></div>{/if}
     <div class="flex items-end gap-1.5 rounded-3xl border px-2 py-1.5">
      <Popover.Root bind:open={emoji}>
       <Popover.Trigger>{#snippet child({props})}<Button {...props} type="button" size="icon" variant="ghost" class="rounded-full" aria-label="Emoji"><Smile/></Button>{/snippet}</Popover.Trigger>
       <Popover.Content side="top" align="start" class="w-auto p-2"><EmojiPicker pick={addEmoji}/></Popover.Content>
      </Popover.Root>
      <Textarea bind:ref={box} bind:value={text} rows={1} maxlength={4000} placeholder="Message…" class="max-h-32 min-h-9 flex-1 resize-none border-0 bg-transparent px-1 py-1.5 text-[15px] shadow-none focus-visible:ring-0 dark:bg-transparent" onkeydown={key} aria-label="Message"/>
      {#if !text.trim()}
       <Tooltip.Root><Tooltip.Trigger>{#snippet child({props})}<label {...props} class="hover:bg-muted grid size-9 shrink-0 cursor-pointer place-items-center rounded-full" aria-label="Send a photo"><ImagePlus class="size-5"/><input type="file" accept="image/jpeg,image/png,image/webp" class="sr-only" disabled={sending} onchange={photo}/></label>{/snippet}</Tooltip.Trigger>{@render tip('Send a photo')}</Tooltip.Root>
       <Tooltip.Root><Tooltip.Trigger>{#snippet child({props})}<Button {...props} type="button" size="icon" variant="ghost" class="rounded-full text-2xl" aria-label="Send a heart" disabled={sending} onclick={()=>{text='❤️';void send()}}>❤️</Button>{/snippet}</Tooltip.Trigger>{@render tip('Send a heart')}</Tooltip.Root>
      {:else}<Button type="submit" size="sm" class="rounded-full bg-sky-600 text-white hover:bg-sky-700" disabled={sending}><Send data-icon="inline-start"/>{sending?'Sending…':'Send'}</Button>{/if}
     </div>
    </form>
   {:else}<p class="text-muted-foreground border-t p-3 text-center text-sm">Your role reads messages but does not send them.</p>{/if}
  {/if}
 </section>
</Card.Root>
</Tooltip.Provider>
{#if starting}<Discover title="New message" close={()=>starting=false} pick={c=>go(`/chat/${c.id}`)}/>{/if}
<style>
 :global(.chat-shell){height:calc(100dvh - 8.5rem);min-height:28rem}
 @media (max-width:1023px){:global(.chat-shell){height:calc(100dvh - var(--tabbar-h,4rem) - 6rem)}}
</style>
