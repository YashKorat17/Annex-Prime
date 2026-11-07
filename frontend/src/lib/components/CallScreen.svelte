<script lang="ts">
 import { Camera, CameraOff, Download, Flashlight, FlashlightOff, Gem, Lock, MessageCircle, Mic, MicOff, PhoneOff, Search, Send, ShoppingBag, SwitchCamera, X, ZoomIn } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { endWords, snapshot, thumbnail, type CallSession } from '$lib/call.svelte';
 import { tone } from '$lib/tone';
 import { clock, imageSrc, type ERPRecord } from '$lib/types';
 // A call on the whole screen, for the team and for customers alike: the other side's picture (or their name on a voice call),
 // this side's camera in the corner (tap it to swap), and the controls. Product live show: the team holds a product to the back
 // camera (flip, torch, zoom) and sends its card, which shows over the customer's picture; a customer asks to see a product from
 // the shop's list; either side saves a still. catalogue (team) is what can be shown, pinned first; askable (customer) what can be asked for.
 type Askable={id:string;name:string;image?:string};
 let {session,peer,about='',catalogue=[],pinned=[],askable=[],close,again}:{session:CallSession;peer:string;about?:string;catalogue?:ERPRecord[];pinned?:string[];askable?:Askable[];close:()=>void;again?:()=>void}=$props();
 let panel=$state<''|'chat'|'products'>('');let swap=$state(false);let find=$state('');let text=$state('');let sending=$state('');
 let big=$state<HTMLVideoElement>();
 let now=$state(Date.now());
 $effect(()=>{const t=setInterval(()=>now=Date.now(),1000);return()=>clearInterval(t)});
 // The caller hears it ring until someone picks up.
 $effect(()=>{if(session.side==='a'&&session.state==='ringing')return tone('out')});
 $effect(()=>{if(panel==='chat')session.unread=0});
 const media=(node:HTMLMediaElement,stream:MediaStream|null)=>{node.srcObject=stream;return {update(next:MediaStream|null){if(node.srcObject!==next)node.srcObject=next}}};
 let ended=$derived(session.state==='ended');
 let seeThem=$derived(session.remoteVideo&&session.peerCamera);
 let seeMe=$derived(!!session.local?.getVideoTracks().length&&session.camera);
 // The big picture is theirs unless swapped (to frame a product on this side's camera), or this side's while theirs is off.
 let mineBig=$derived(seeMe&&(swap||!seeThem));
 let status=$derived(ended?endWords(session):session.state==='ringing'?'Ringing…':session.state==='connecting'?(session.answeredBy?`${session.answeredBy} answered · connecting…`:'Connecting…'):session.state==='reconnecting'?'Reconnecting…':clock(Math.max(0,(now-session.liveAt)/1000)));
 const initials=(name:string)=>name.split(/\s+/).map(w=>w[0]).join('').slice(0,2).toUpperCase();
 let team=$derived(catalogue.length>0);
 let products=$derived.by(()=>{const q=find.trim().toLowerCase();const rows=catalogue.filter(p=>!q||[p.name,p.code,p.group,p.category,p.purity].join(' ').toLowerCase().includes(q));return [...rows.filter(p=>pinned.includes(p.id)),...rows.filter(p=>!pinned.includes(p.id))].slice(0,60)});
 let asking=$derived.by(()=>{const q=find.trim().toLowerCase();return askable.filter(p=>!q||p.name.toLowerCase().includes(q)).slice(0,60)});
 // A product's card goes with a small photo; the customer's page shows it over the picture.
 async function show(p:ERPRecord){sending=p.id;try{const photo=p.images[0]?await thumbnail(imageSrc(p.images[0])).catch(()=>undefined):undefined;
  if(!session.show({id:p.id,name:p.name,code:p.code||undefined,group:p.group||p.category||undefined,purity:p.purity||undefined,photo}))toast.error('Not connected yet');else panel=''}finally{sending=''}}
 function ask(p:Askable){if(session.ask(p.id,p.name)){toast.success(`Asked to see ${p.name}`);panel=''}else toast.error('Not connected yet')}
 function say(e:SubmitEvent){e.preventDefault();if(session.say(text))text=''}
 function still(){if(!big||!snapshot(big,`${peer.replace(/[^\w]+/g,'-')}-${new Date().toISOString().slice(0,19).replace(/[:T]/g,'-')}`))toast.error('No picture to save yet');else toast.success('Photo saved to your downloads')}
 const key=(e:KeyboardEvent)=>{if(e.key==='Escape'&&panel){e.preventDefault();panel=''}};
</script>

<svelte:window onkeydown={key}/>
{#snippet round(label:string,Icon:typeof Mic,act:()=>void,on=false,danger=false)}
 <button type="button" class={['grid size-12 shrink-0 place-items-center rounded-full transition-colors sm:size-14',danger?'bg-red-600 text-white hover:bg-red-700':on?'bg-white text-black hover:bg-white/85':'bg-white/15 text-white hover:bg-white/25']} aria-label={label} title={label} aria-pressed={danger?undefined:on} onclick={act}><Icon class="size-5"/></button>
{/snippet}

<div class="fixed inset-0 z-[70] flex flex-col bg-neutral-950 text-white" role="dialog" aria-modal="true" aria-label={`Call with ${peer}`}>
 <!-- Their sound plays here; the pictures stay muted. -->
 {#if !ended}<audio autoplay use:media={session.remote}></audio>{/if}
 <div class="relative min-h-0 flex-1 overflow-hidden">
  {#if !ended&&(mineBig||seeThem)}
   <video bind:this={big} autoplay playsinline muted use:media={mineBig?session.local:session.remote} class={['size-full bg-black object-contain',mineBig&&session.facing==='user'&&'-scale-x-100']}></video>
  {:else}
   <div class="grid size-full place-items-center p-6 text-center"><div class="grid justify-items-center gap-3">
    <span class={['grid size-24 place-items-center rounded-full bg-white/10 text-3xl font-semibold',session.state==='ringing'&&'animate-pulse']}>{initials(peer)||'?'}</span>
    <div class="text-xl font-semibold">{peer}</div>
    <div class="text-white/70">{status}</div>
    {#if session.error&&ended}<p class="max-w-sm text-sm text-white/60">{session.error}</p>{/if}
    {#if !ended&&session.state==='live'&&!seeThem}<p class="text-sm text-white/50">{session.remoteVideo?'Their camera is off':'Voice call'}{session.peerMuted?' · muted':''}</p>{/if}
   </div></div>
  {/if}

  <!-- Who and how long, over the picture. -->
  <div class="absolute inset-x-0 top-0 flex items-start justify-between gap-3 bg-linear-to-b from-black/70 to-transparent p-3 pt-[max(0.75rem,var(--safe-top,0px))] sm:p-4">
   <div class="min-w-0"><div class="truncate font-semibold">{peer}</div><div class="flex items-center gap-1.5 text-sm text-white/75"><span class="tabular-nums">{status}</span>{#if session.state==='live'}<span class="inline-flex items-center gap-1" title="Sound and picture go straight between the two devices, encrypted"><Lock class="size-3"/>Encrypted</span>{/if}{#if session.peerMuted&&!ended}<MicOff class="size-3.5" aria-label="They are muted"/>{/if}</div>{#if about}<div class="truncate text-xs text-white/60">{about}</div>{/if}</div>
   {#if !ended&&seeMe&&(seeThem)}<button type="button" class="h-36 w-24 shrink-0 overflow-hidden rounded-lg border border-white/30 bg-black shadow-lg sm:h-44 sm:w-32" aria-label="Swap pictures" title="Swap pictures" onclick={()=>swap=!swap}>
    <video autoplay playsinline muted use:media={mineBig?session.remote:session.local} class={['size-full object-cover',!mineBig&&session.facing==='user'&&'-scale-x-100']}></video>
   </button>{:else if !ended&&seeMe&&!seeThem&&session.state!=='live'}<span class="rounded-full bg-black/50 px-2 py-0.5 text-xs">Your camera</span>{/if}
  </div>

  <!-- What a customer asked to see (team), and the product shown on camera (customer). -->
  {#if !ended&&team&&session.asks.length}<div class="absolute inset-x-3 top-24 grid justify-items-start gap-1.5 sm:top-28">
   {#each session.asks as a (a.id)}{@const p=catalogue.find(x=>x.id===a.id)}<div class="flex max-w-full items-center gap-2 rounded-full bg-white px-3 py-1.5 text-sm text-black shadow"><ShoppingBag class="size-4 shrink-0"/><span class="truncate">Asks to see <b>{a.name}</b></span>{#if p}<button type="button" class="shrink-0 rounded-full bg-black px-2.5 py-0.5 text-xs font-medium text-white" disabled={!!sending} onclick={()=>show(p)}>Show card</button>{/if}<button type="button" class="shrink-0" aria-label="Dismiss" onclick={()=>session.asks=session.asks.filter(x=>x.id!==a.id)}><X class="size-4"/></button></div>{/each}
  </div>{/if}
  {#if !ended&&(session.shown||session.showing)}{@const p=(session.shown??session.showing)!}
   <div class="absolute bottom-3 left-3 flex max-w-[min(26rem,calc(100%-1.5rem))] gap-3 rounded-xl bg-white p-2.5 text-black shadow-xl">
    {#if p.photo}<img src={p.photo} alt="" class="size-20 shrink-0 rounded-md object-cover"/>{:else}<span class="grid size-20 shrink-0 place-items-center rounded-md bg-muted"><Gem class="text-muted-foreground size-6"/></span>{/if}
    <div class="min-w-0 flex-1"><div class="label">{session.shown?'Showing you':'You are showing'}</div><div class="font-semibold break-words">{p.name}</div><div class="label">{[p.code,p.purity,p.group].filter(Boolean).join(' · ')}</div>{#if p.weight}<div class="text-sm tabular-nums">{p.weight}</div>{/if}</div>
    <button type="button" class="self-start" aria-label="Hide card" onclick={()=>{if(session.shown)session.shown=null;else session.showing=null}}><X class="size-4"/></button>
   </div>
  {/if}

  <!-- Chat, or products to show (team) or to ask about (customer). -->
  {#if panel&&!ended}
   <aside class="absolute inset-x-0 bottom-0 flex max-h-[70%] flex-col rounded-t-2xl bg-white text-black shadow-2xl sm:inset-y-3 sm:right-3 sm:left-auto sm:max-h-none sm:w-96 sm:rounded-2xl" aria-label={panel==='chat'?'Chat':'Products'}>
    <div class="flex items-center justify-between gap-2 border-b px-4 py-3"><h2 class="font-semibold">{panel==='chat'?'Chat':team?'Show a product':'Ask to see a product'}</h2><button type="button" aria-label="Close" onclick={()=>panel=''}><X class="size-5"/></button></div>
    {#if panel==='chat'}
     <ol class="grid min-h-24 flex-1 content-start gap-2 overflow-y-auto p-3">{#each session.chat as m,i (i)}<li class={['max-w-[85%] rounded-2xl px-3 py-2 text-sm break-words whitespace-pre-wrap',m.mine?'justify-self-end bg-black text-white':'justify-self-start bg-muted']}>{m.text}</li>{:else}<li class="label p-2 text-center">Messages go only to {peer}, for this call.</li>{/each}</ol>
     <form class="flex gap-2 border-t p-3" onsubmit={say}><input class="min-w-0 flex-1 rounded-md border px-3 py-2 text-sm outline-none focus:border-black" placeholder="Type a message" maxlength={1000} bind:value={text} aria-label="Message"/><button type="submit" class="grid size-10 place-items-center rounded-md bg-black text-white" aria-label="Send"><Send class="size-4"/></button></form>
    {:else}
     <div class="relative border-b p-3"><Search class="text-muted-foreground pointer-events-none absolute top-5 left-5 size-4"/><input class="w-full rounded-md border py-2 pr-3 pl-8 text-sm outline-none focus:border-black" placeholder="Search products" bind:value={find} aria-label="Search products"/></div>
     <ul class="grid flex-1 content-start overflow-y-auto p-1">
      {#if team}{#each products as p (p.id)}<li><button type="button" class="flex w-full items-center gap-3 rounded-md px-2 py-2 text-left hover:bg-muted disabled:opacity-50" disabled={!!sending} onclick={()=>show(p)}>
        {#if p.images[0]}<img src={imageSrc(p.images[0])} alt="" loading="lazy" class="size-11 shrink-0 rounded object-cover"/>{:else}<span class="grid size-11 shrink-0 place-items-center rounded bg-muted"><Gem class="text-muted-foreground size-4"/></span>{/if}
        <span class="min-w-0 flex-1"><span class="block truncate font-medium">{p.name}</span><span class="label block truncate">{[p.code,p.purity,p.group].filter(Boolean).join(' · ')}{pinned.includes(p.id)?' · on their list':''}</span></span>
        <span class="label shrink-0">{sending===p.id?'Sending…':'Show'}</span></button></li>{:else}<li class="label p-3">No product matches.</li>{/each}
      {:else}{#each asking as p (p.id)}<li><button type="button" class="flex w-full items-center gap-3 rounded-md px-2 py-2 text-left hover:bg-muted" onclick={()=>ask(p)}>
        {#if p.image}<img src={p.image} alt="" loading="lazy" class="size-11 shrink-0 rounded object-cover"/>{:else}<span class="grid size-11 shrink-0 place-items-center rounded bg-muted"><Gem class="text-muted-foreground size-4"/></span>{/if}
        <span class="min-w-0 flex-1 truncate font-medium">{p.name}</span><span class="label shrink-0">Ask</span></button></li>{:else}<li class="label p-3">No product matches.</li>{/each}{/if}
     </ul>
    {/if}
   </aside>
  {/if}
 </div>

 <!-- Controls. -->
 <div class="flex flex-col items-center gap-3 bg-black px-3 pt-3 pb-[max(1rem,var(--safe-bottom,0px))]">
  {#if ended}
   <div class="flex flex-wrap justify-center gap-2">{#if again}<button type="button" class="rounded-full bg-white px-5 py-2.5 font-medium text-black hover:bg-white/85" onclick={again}>Call again</button>{/if}<button type="button" class="rounded-full bg-white/15 px-5 py-2.5 font-medium hover:bg-white/25" onclick={close}>Close</button></div>
  {:else}
   {#if session.zoomRange&&seeMe}{@const z=session.zoomRange}<label class="flex w-full max-w-xs items-center gap-2 text-sm text-white/80"><ZoomIn class="size-4 shrink-0"/><span class="sr-only">Zoom</span><input type="range" class="w-full accent-white" min={z.min} max={z.max} step={z.step} value={session.zoom} oninput={e=>void session.setZoom(Number(e.currentTarget.value))}/></label>{/if}
   <div class="no-scrollbar flex max-w-full items-center gap-2 overflow-x-auto sm:gap-3">
    {@render round(session.muted?'Unmute':'Mute',session.muted?MicOff:Mic,()=>session.toggleMute(),session.muted)}
    {#if session.local?.getVideoTracks().length}
     {@render round(session.camera?'Turn camera off':'Turn camera on',session.camera?Camera:CameraOff,()=>session.toggleCamera(),!session.camera)}
     {#if session.cameras>1}{@render round(session.facing==='user'?'Use the back camera':'Use the front camera',SwitchCamera,()=>void session.flip().catch(()=>toast.error('The other camera could not start')))}{/if}
     {#if session.canTorch}{@render round(session.torch?'Light off':'Light on',session.torch?FlashlightOff:Flashlight,()=>void session.setTorch(!session.torch),session.torch)}{/if}
    {/if}
    {#if team||askable.length}{@render round(team?'Show a product':'Ask to see a product',ShoppingBag,()=>{find='';panel=panel==='products'?'':'products'},panel==='products')}{/if}
    <span class="relative">{@render round('Chat',MessageCircle,()=>panel=panel==='chat'?'':'chat',panel==='chat')}{#if session.unread&&panel!=='chat'}<span class="absolute -top-0.5 -right-0.5 grid min-w-5 place-items-center rounded-full bg-red-600 px-1 text-xs font-semibold tabular-nums">{session.unread}</span>{/if}</span>
    {#if mineBig||seeThem}{@render round('Save a photo',Download,still)}{/if}
    {@render round(session.state==='ringing'?'Cancel':'End call',PhoneOff,()=>void session.hangUp(),false,true)}
   </div>
  {/if}
 </div>
</div>
