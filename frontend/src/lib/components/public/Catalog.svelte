<script lang="ts">
 import './link.css';
 import { onMount, tick, untrack } from 'svelte';
 import { flip } from 'svelte/animate';
 import { slide } from 'svelte/transition';
 import { ArrowUpRight, Clock, Link2Off, Mail, MapPin, Menu, MessageCircle, PackageOpen, Phone, Search, SearchX, Users, WifiOff, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import * as Empty from '$lib/components/ui/empty';
 import * as InputGroup from '$lib/components/ui/input-group';
 import * as Item from '$lib/components/ui/item';
 import * as Sheet from '$lib/components/ui/sheet';
 import * as Table from '$lib/components/ui/table';
 import { linkAccents } from '$lib/accents';
 import { takeEarly } from '$lib/early';
 import { lang, languages, setLang } from '$lib/i18n.svelte';
 import { canGoBack, go, goBack, route } from '$lib/router.svelte';
 import { headOf, noContact, placeOf, plain, said, still, toHead, toItem, toPage, type LinkContact, type LinkPlace, type LinkShown } from '$lib/linkpage';
 import { bootDone } from '$lib/boot';
 import { drawn, fly, land, settled, shotOf } from '$lib/flight';
 import LinkBanners from './LinkBanners.svelte';
 import LinkCard from './LinkCard.svelte';
 import LinkPhoto from './LinkPhoto.svelte';
 import LinkProduct from './LinkProduct.svelte';
 // A link as its visitors see it (/catalog/<token>): banners, a menu with the business's own pages, the categories beside the
 // products, a search, and each product up close. The server works out every line from the records as they are now
 // (brochures.rs), so a new photo, rate or stock shows here by itself; the page asks again every minute while it is looked at,
 // and when the visitor comes back to it. Searching and sorting out happen here, in what the page already has: a crowd
 // looking through a link costs the server nothing more. Its look is the app's own (Inter, shadcn components); how it moves is
 // in link.css.
 let {token}:{token:string}=$props();
 let data=$state.raw<LinkShown|null>(null);
 // Why there is nothing to show: the link ended, or the page is still trying (busy: too many at once, offline: no internet).
 let trouble=$state<''|'ended'|'busy'|'offline'>('');
 let had='',read=0,timer:ReturnType<typeof setTimeout>|undefined;
 async function load(tries=0){
  clearTimeout(timer);read=Date.now();
  const path=`/public/brochures/${encodeURIComponent(token)}`;let wait=60;
  try{
   const res=await ((tries?undefined:takeEarly(path))??fetch(`/api${path}`,{credentials:'same-origin'}));
   if(res.ok){const text=await res.text();trouble='';if(text!==had){const first=!had;had=text;const next=(JSON.parse(text) as {data:LinkShown}).data;data=next;document.title=next.title===next.business.name?next.title:`${next.title} · ${next.business.name}`;
     // A category that was sent to someone opens at its products, past the banners.
     if(first&&at.head!==null&&!route.back){await tick();shelf?.scrollIntoView({behavior:'instant',block:'start'})}}}
   else if(res.status===404){data=null;had='';trouble='ended';return}
   // Busy for a moment: what is shown stays, and the page tries again by itself, each visitor at a time of their own.
   else{if(!data)trouble='busy';wait=Math.min(60,Math.max(Number(res.headers.get('Retry-After'))||0,3*2**Math.min(tries,4))*(0.7+Math.random()*0.6))}
  }catch{if(!data)trouble='offline';wait=Math.min(60,3*2**Math.min(tries,4))}
  timer=setTimeout(()=>{if(!document.hidden)void load(trouble?tries+1:0)},wait*1000);
 }
 onMount(()=>{
  void load();
  const back=()=>{if(!document.hidden&&trouble!=='ended'&&Date.now()-read>15_000)void load()},online=()=>{if(trouble==='offline')void load()};
  document.addEventListener('visibilitychange',back);addEventListener('online',online);
  return()=>{clearTimeout(timer);document.removeEventListener('visibilitychange',back);removeEventListener('online',online)};
 });
 // The outline of the page (boot.ts) stands until there is something to show in its place.
 $effect(()=>{if(data||trouble)void tick().then(bootDone)});
 const home=$derived(`/catalog/${encodeURIComponent(token)}`);
 const photo=(id:string,small=false)=>`/api/public/brochures/${encodeURIComponent(token)}/media/${encodeURIComponent(id)}${small?'-s':''}.jpg`;
 // The colour chosen for the link takes the place of the page's blue (link.css): on its buttons and the focus ring, in the
 // panels over the page too.
 $effect(()=>{
  const accent=data?.accent;if(!accent||!linkAccents[accent])return;
  const s=document.documentElement.style,colour=`rgb(${linkAccents[accent].rgb.join(' ')})`;
  s.setProperty('--primary',colour);s.setProperty('--ring',colour);
  return()=>{s.removeProperty('--primary');s.removeProperty('--ring')};
 });

 // ---------- what is on the link ----------
 let items=$derived(data?.items??[]);
 let pages=$derived(data?.pages??[]);
 // What the business wrote for this link stands before what its account says.
 let reach=$derived<LinkContact>({...noContact(),...data?.contact,phone:data?.contact?.phone||data?.business.phone||'',email:data?.contact?.email||data?.business.email||'',address:data?.contact?.address||data?.business.place||''});
 let hasReach=$derived(Object.values(reach).some(Boolean));
 let socials=$derived(([['Instagram',reach.instagram],['Facebook',reach.facebook],['YouTube',reach.youtube]] as [string,string][]).filter(x=>x[1]));
 let look=$derived(data?.style??'cards');
 let q=$state('');let finding=$state(false);let limit=$state(24);
 let words=$derived(plain(q).split(/\s+/).filter(Boolean));
 let index=$derived(items.map(x=>({x,head:headOf(x),text:plain([x.title,headOf(x),x.notes,...x.facts.map(f=>f[1])].join(' '))})));
 let matches=$derived(words.length?index.filter(r=>words.every(w=>r.text.includes(w))):index);
 // The categories, by name, with what has none at the end; each says how many of what is searched for it holds.
 const last=(s:string)=>!s?3:s==='CAD designs'?2:s==='Other products'?1:0;
 let heads=$derived.by(()=>{const all=new Map<string,number>();for(const r of index)all.set(r.head,0);for(const r of matches)all.set(r.head,(all.get(r.head)??0)+1);return [...all].map(([name,count])=>({name,count})).sort((a,b)=>last(a.name)-last(b.name)||a.name.localeCompare(b.name,undefined,{numeric:true}))});
 let labels=$derived([...new Set(items.flatMap(x=>x.facts.map(f=>f[0])))]);

 // ---------- where the visitor is ----------
 // The address says it (linkpage.ts placeOf), so Back works as on any site, and each product can be sent to someone.
 let at=$state.raw<LinkPlace>(placeOf(route.hash));
 let head=$state<string|null>(untrack(()=>at.head));
 // The product whose photo is on its way between its card and the panel (flight.ts): its card shows none meanwhile, and the
 // panel, while it opens or closes (flying), shows none either.
 let lit=$state('');let flying=$state(false);
 let shelf=$state<HTMLElement>();let barH=$state(52);
 let list=$derived((head===null?matches:matches.filter(r=>r.head===head)).map(r=>r.x));
 let open=$derived(at.see?items.find(x=>x.id===at.see):undefined);
 let page=$derived(at.view==='page'?pages.find(p=>p.id===at.page):undefined);
 $effect(()=>{const to=placeOf(route.hash);untrack(()=>void move(to))});
 // A product's photo in its card, and in the frame that cuts it, when it is in sight below the bar.
 function cardShot(id:string){const frame=[...shelf?.querySelectorAll<HTMLElement>(`[data-photo="${CSS.escape(id)}"]`)??[]].find(x=>x.offsetParent),r=frame?.getBoundingClientRect();return r&&r.bottom>barH?shotOf(frame!.querySelector('img'),frame):undefined}
 const panel=()=>document.querySelector<HTMLElement>('[data-lk-panel]');
 let moves=0;
 async function move(to:LinkPlace){
  const from=at;if((['view','page','head','see'] as const).every(k=>to[k]===from[k]))return;
  const back=route.back,turn=++moves;
  // One that is still on its way is put down first, so a quick second press never leaves two.
  land();
  // Under an open product the page stays as it was.
  const change=()=>{at=to;if(!to.see&&to.view==='products'&&to.head!==head){head=to.head;limit=24}if(!to.see&&to.view==='products'&&to.head===null&&!back&&!route.hash)q='';menu=false;return tick()};
  const opens=!!to.see&&!from.see,closes=!to.see&&!!from.see,travels=!!data&&!still()&&!route.swiped;
  if(opens&&travels){
   const card=cardShot(to.see);
   if(card){
    flying=true;await change();
    // The panel is there a moment after it is asked for. Its photo has the shape of the small one, which is here already.
    let place:ReturnType<typeof shotOf>;
    for(let i=0;i<8&&!place&&turn===moves;i++){const box=panel(),img=box?.querySelector<HTMLImageElement>('.lk-shot img');if(box&&img)place=settled(box,()=>shotOf(img,img,card));if(!place)await drawn()}
    if(place&&turn===moves){lit=to.see;await fly(card,place)}
    if(turn===moves){lit='';flying=false}
    return;
   }
  }
  if(closes&&travels){
   // Its first photo goes back into the card; another one does not belong there, and the panel goes by itself.
   const img=panel()?.querySelector<HTMLImageElement>('.lk-shot[data-first] img'),here=img?.closest('[data-shown]')?shotOf(img):undefined;
   await change();
   const card=here&&cardShot(from.see);
   if(here&&card&&turn===moves){lit=from.see;flying=true;await fly(here,card,420)}
   if(turn===moves){lit='';flying=false}
   return;
  }
  lit='';flying=false;await change();
  if(!back&&!to.see&&to.head!==null)toShelf();
 }
 // Choosing a category from far down brings its first products into sight.
 function toShelf(){if(shelf&&shelf.getBoundingClientRect().top<0)scrollTo({top:shelf.getBoundingClientRect().top+scrollY-barH-12,behavior:still()?'auto':'smooth'})}
 const close=()=>canGoBack()?goBack():go(home,true);
 function turn(by:number){const i=list.findIndex(x=>x.id===at.see);if(i<0||list.length<2)return;go(toItem(list[(i+by+list.length)%list.length].id),true)}
 // What is found stands at the top of the page, as the banners step aside for it.
 function typed(){limit=24;if(at.view!=='products')go('#products');else if(scrollY)scrollTo({top:0,behavior:'instant'})}
 function clear(){q='';limit=24}
 let menu=$state(false);
 // More of the list is drawn as the visitor comes near its end.
 const more=(node:HTMLElement)=>{const io=new IntersectionObserver(e=>{if(e[0].isIntersecting)limit+=24},{rootMargin:'900px'});io.observe(node);return()=>io.disconnect()};
 // The mark behind the chosen category (link.css .lk-mark) goes where that category stands. In a phone's row of them the row
 // moves too, so the chosen one is in sight; the page itself never does.
 const mark=(node:HTMLElement)=>{
  void head;void heads;
  const put=()=>{const on=node.querySelector<HTMLElement>('[aria-current]');for(const [k,v] of [['--x',on?.offsetLeft],['--y',on?.offsetTop],['--w',on?.offsetWidth],['--h',on?.offsetHeight]] as const)node.style.setProperty(k,`${v??0}px`);return on};
  const on=put();
  if(on&&node.scrollWidth>node.clientWidth)node.scrollTo({left:on.offsetLeft-(node.clientWidth-on.offsetWidth)/2,behavior:still()||node.dataset.ready===undefined?'auto':'smooth'});
  const ready=requestAnimationFrame(()=>node.dataset.ready=''),watch=new ResizeObserver(put);watch.observe(node);
  return()=>{cancelAnimationFrame(ready);watch.disconnect()};
 };
 const pieces=(n:number)=>n===1?'1 design':`${n} designs`;
 const hello=$derived(data?`https://wa.me/${reach.whatsapp}?text=${encodeURIComponent(`Hello ${data.business.name}, I am looking at your designs: ${location.origin}${home}`)}`:'');
 const flipped=()=>({duration:still()?0:520,easing:(t:number)=>1-(1-t)**4});
</script>

{#snippet finder(css:string,focus=false)}
 <InputGroup.Root class={['h-10 rounded-full border-transparent bg-muted shadow-none',css]}>
  <InputGroup.Addon class="pl-3.5"><Search/></InputGroup.Addon>
  <InputGroup.Input type="search" class="[--color-white:transparent] text-base md:text-sm [&::-webkit-search-cancel-button]:hidden" bind:value={q} oninput={typed} placeholder="Search designs" aria-label="Search designs" autocomplete="off" enterkeyhint="search" {@attach (node:HTMLElement)=>{if(focus)node.focus()}}/>
  {#if q}<InputGroup.Addon align="inline-end"><InputGroup.Button size="icon-xs" class="rounded-full" aria-label="Clear the search" onclick={clear}><X/></InputGroup.Button></InputGroup.Addon>{/if}
 </InputGroup.Root>
{/snippet}

{#snippet links(css:string)}
 <a href={home} class={css} aria-current={at.view==='products'?'page':undefined}>Designs</a>
 {#each pages as p (p.id)}<a href={toPage(p.id)} class={css} aria-current={at.view==='page'&&at.page===p.id?'page':undefined} translate="no">{p.title}</a>{/each}
 {#if hasReach}<a href="#contact" class={css} aria-current={at.view==='contact'?'page':undefined}>Contact</a>{/if}
{/snippet}

{#snippet everyHead(css:string)}
 <a href={toHead(null)} class={css} aria-current={head===null||undefined}><span>All designs</span><span class="text-xs tabular-nums opacity-60">{matches.length}</span></a>
 {#each heads as h (h.name)}<a href={toHead(h.name)} class={[css,!h.count&&'opacity-40']} aria-current={head===h.name||undefined}><span class="min-w-0 break-words" translate="no">{h.name||'Others'}</span><span class="text-xs tabular-nums opacity-60">{h.count}</span></a>{/each}
{/snippet}

{#snippet way(Icon:typeof Phone,label:string,value:string,href='',out=false)}
 {#snippet said()}<Item.Media variant="icon" class="size-11 rounded-full bg-background"><Icon/></Item.Media><Item.Content><span class="text-sm text-muted-foreground">{label}</span><span class="text-base font-medium break-words whitespace-pre-line sm:text-lg" translate="no">{value}</span></Item.Content>{#if out}<Item.Actions><ArrowUpRight class="size-5 text-muted-foreground"/></Item.Actions>{/if}{/snippet}
 {#if href}<Item.Root class="rounded-[1.125rem] bg-muted p-5 [a]:hover:bg-accent">{#snippet child({props})}<a {href} target={out?'_blank':undefined} rel={out?'noopener noreferrer':undefined} {...props}>{@render said()}</a>{/snippet}</Item.Root>
 {:else}<Item.Root class="rounded-[1.125rem] bg-muted p-5">{@render said()}</Item.Root>{/if}
{/snippet}

{#snippet alone(Icon:typeof Phone,title:string,text:string)}
 <Empty.Root class="min-h-dvh"><Empty.Header class="lk-come max-w-md"><Empty.Media variant="icon" class="mb-4 size-16 rounded-full"><Icon class="size-7"/></Empty.Media><Empty.Title class="text-3xl font-semibold tracking-[-0.03em] sm:text-4xl">{title}</Empty.Title><Empty.Description class="text-base sm:text-lg">{text}</Empty.Description></Empty.Header></Empty.Root>
{/snippet}

<div class="lk flex min-h-dvh flex-col text-base" style:--bar={`${barH}px`}>
{#if !data}
 {#if trouble==='ended'}{@render alone(Link2Off,'This link has ended','Ask the business that sent it to you for a new one.')}
 {:else if trouble==='busy'}{@render alone(Users,'Many people are looking right now','The page opens by itself in a moment. You do not need to reload it.')}
 {:else if trouble==='offline'}{@render alone(WifiOff,'No internet connection','The page opens by itself once you are connected again.')}
 {:else}
  <!-- The page's outline stands over this meanwhile (boot.ts). -->
  <span class="sr-only" role="status">Opening…</span>
 {/if}
{:else}
 {#if data.notice}<p class="bg-muted px-4 py-2.5 text-center text-sm text-balance" translate="no">{data.notice}</p>{/if}
 <header class="sticky top-0 z-30 border-b border-foreground/8 bg-background/75 pt-(--safe-top) backdrop-blur-xl backdrop-saturate-150" bind:clientHeight={barH}>
  <div class="mx-auto flex h-13 max-w-7xl items-center gap-2 px-4 sm:px-6">
   <a href={home} class="flex min-w-0 items-center gap-2.5 lg:flex-1" translate="no">{#if data.business.logo}<img src={photo(data.business.logo,true)} alt="" class="h-8 max-w-24 rounded-md bg-[#fff] object-contain"/>{/if}<span class="truncate text-lg font-semibold tracking-[-0.02em]">{data.business.name}</span></a>
   {#if pages.length||hasReach}<nav class="hidden items-center gap-7 px-6 lg:flex" aria-label="Pages">{@render links('max-w-44 truncate py-2 text-sm text-muted-foreground transition-colors duration-300 hover:text-foreground aria-[current=page]:text-foreground')}</nav>{/if}
   <div class="ml-auto flex items-center justify-end gap-1 lg:flex-1">
    {@render finder('hidden w-52 transition-[width] duration-500 ease-(--sheet) focus-within:w-72 md:flex')}
    <Button variant="ghost" size="icon" class="rounded-full md:hidden" aria-label="Search" aria-expanded={finding} onclick={()=>{finding=!finding;if(!finding)clear()}}>{#if finding}<X class="size-5"/>{:else}<Search class="size-5"/>{/if}</Button>
    {#if pages.length||hasReach}<Button variant="ghost" size="icon" class="-mr-2 rounded-full lg:hidden" aria-label="Menu" onclick={()=>menu=true}><Menu class="size-5"/></Button>{/if}
   </div>
  </div>
  {#if finding}<div class="px-4 pb-3 md:hidden" transition:slide={{duration:still()?0:320}}>{@render finder('',true)}</div>{/if}
 </header>

 <main class="flex-1">
 {#if at.view==='page'&&page}
  <article class="lk-page" translate="no">
   <h1 class="mx-auto max-w-4xl px-5 pt-16 pb-10 text-center text-[2.75rem] leading-[1.05] font-semibold tracking-[-0.035em] text-balance break-words sm:pt-24 sm:pb-14 sm:text-7xl">{page.title}</h1>
   {#if page.image}<div class="lk-settle lk-band mx-auto max-w-7xl px-4 sm:px-6"><div class="overflow-clip rounded-[1.25rem] bg-muted sm:rounded-[1.75rem]"><img src={photo(page.image)} alt="" class="lk-drift aspect-4/3 w-full object-cover sm:aspect-21/9"/></div></div>{/if}
   <div class="lk-ink mx-auto grid max-w-3xl gap-8 px-5 py-14 text-xl leading-snug font-semibold tracking-[-0.015em] sm:gap-10 sm:py-24 sm:text-[1.75rem] sm:leading-[1.35]">{#each page.text.split(/\n\s*\n/).filter(p=>p.trim()) as p,i (i)}<p class="break-words whitespace-pre-line">{p.trim()}</p>{/each}</div>
  </article>
 {:else if at.view==='contact'&&hasReach}
  <article class="lk-page mx-auto max-w-5xl px-4 pt-16 pb-20 sm:px-6 sm:pt-24 sm:pb-28">
   <div class="grid justify-items-center gap-4 pb-12 text-center sm:pb-16"><h1 class="text-[2.75rem] leading-[1.05] font-semibold tracking-[-0.035em] sm:text-7xl">Contact</h1><p class="text-lg text-muted-foreground sm:text-2xl" translate="no">{data.business.name}</p>
    {#if reach.whatsapp}<Button size="lg" class="mt-3 h-12 rounded-full px-7 text-base transition active:scale-95" href={hello} target="_blank" rel="noopener noreferrer"><MessageCircle class="size-5"/>Message on WhatsApp</Button>{/if}</div>
   <div class="grid gap-4 sm:grid-cols-2">
    {#if reach.phone}{@render way(Phone,'Phone',reach.phone,`tel:${reach.phone.replace(/[^\d+]/g,'')}`)}{/if}
    {#if reach.email}{@render way(Mail,'Email',reach.email,`mailto:${reach.email}`)}{/if}
    {#if reach.address}{@render way(MapPin,'Address',reach.address,reach.map,!!reach.map)}{:else if reach.map}{@render way(MapPin,'Directions','Google Maps',reach.map,true)}{/if}
    {#if reach.hours}{@render way(Clock,'Open',reach.hours)}{/if}
   </div>
   {#if socials.length}<div class="mt-8 flex flex-wrap justify-center gap-2.5" translate="no">{#each socials as [name,href] (name)}<Button variant="secondary" size="lg" class="h-11 rounded-full px-6" {href} target="_blank" rel="noopener noreferrer">{name}<ArrowUpRight class="size-4"/></Button>{/each}</div>{/if}
  </article>
 {:else}
  {#if !words.length}<div class="overflow-clip" transition:slide={{duration:still()?0:420}}><LinkBanners {data} {photo}/></div>{/if}
  <div id="products" bind:this={shelf} class={['mx-auto max-w-7xl scroll-mt-(--bar) px-4 sm:px-6',heads.length>1&&'lg:grid lg:grid-cols-[14rem_minmax(0,1fr)] lg:gap-10 xl:grid-cols-[15rem_minmax(0,1fr)] xl:gap-14']}>
   {#if heads.length>1}
    <nav class="hidden pt-16 pb-14 lg:block" aria-label="Categories"><div class="lk-mark no-scrollbar sticky top-[calc(var(--bar)+1.5rem)] isolate grid max-h-[calc(100dvh-var(--bar)-3rem)] content-start overflow-y-auto" {@attach mark}>{@render everyHead('relative z-10 flex items-baseline justify-between gap-3 rounded-full px-4 py-2.5 text-[0.9375rem] font-medium text-muted-foreground transition-colors duration-300 hover:text-foreground aria-[current]:text-foreground')}</div></nav>
    <nav class="sticky top-(--bar) z-20 -mx-4 mt-8 bg-background/75 backdrop-blur-xl backdrop-saturate-150 sm:-mx-6 lg:hidden" aria-label="Categories"><div class="lk-mark no-scrollbar relative isolate flex overflow-x-auto px-4 py-2.5 sm:px-6" {@attach mark}>{@render everyHead('relative z-10 flex shrink-0 items-baseline gap-2 rounded-full px-4 py-2 text-sm font-medium whitespace-nowrap text-muted-foreground transition-colors duration-300 aria-[current]:text-foreground')}</div></nav>
   {/if}
   <section class={['min-w-0 pb-20 sm:pb-28 lg:pt-16',heads.length>1?'pt-6':'pt-12']}>
    <div class="mb-6 flex flex-wrap items-baseline justify-between gap-x-6 gap-y-1 sm:mb-8">
     <h2 class="min-w-0 text-3xl font-semibold tracking-[-0.03em] break-words sm:text-4xl" translate={head?'no':undefined}>{head===null?'All designs':head||'Others'}</h2>
     <span class="text-sm text-muted-foreground tabular-nums sm:text-base" role="status">{pieces(list.length)}</span>
    </div>
    {#if at.see&&!open}<p class="mb-6 rounded-2xl bg-muted px-5 py-4 text-sm">The design you were sent is not on this page any more. Here is everything else.</p>{/if}
    {#if !list.length}
     <Empty.Root class="rounded-[1.125rem] bg-muted py-20"><Empty.Header><Empty.Media>{#if words.length}<SearchX class="size-9 text-muted-foreground"/>{:else}<PackageOpen class="size-9 text-muted-foreground"/>{/if}</Empty.Media>
      {#if words.length}<Empty.Title class="text-xl font-semibold">Nothing here matches “<span translate="no">{q.trim()}</span>”</Empty.Title>{#if head===null||!matches.length}<Empty.Description class="text-base">Try a shorter word, or a part of the code.</Empty.Description>{/if}
      {:else}<Empty.Title class="text-xl font-semibold">Nothing is on this page right now</Empty.Title><Empty.Description class="text-base">New designs show here as soon as the business adds them.</Empty.Description>{/if}</Empty.Header>
      {#if words.length}<Empty.Content>{#if head!==null&&matches.length}<Button class="h-11 rounded-full px-6" href={toHead(null)}>Show {pieces(matches.length)} in other categories</Button>{:else}<Button class="h-11 rounded-full px-6" onclick={clear}>Show all designs</Button>{/if}</Empty.Content>{/if}
     </Empty.Root>
    {:else if look==='table'}
     <div class="hidden md:block"><Table.Root class="text-[0.9375rem]"><Table.Header><Table.Row><Table.Head class="w-20"></Table.Head><Table.Head class="px-3">Name</Table.Head>{#each labels as l (l)}<Table.Head class="px-3">{l}</Table.Head>{/each}</Table.Row></Table.Header><Table.Body translate="no">
      {#each list.slice(0,limit) as x (x.id)}{const say=$derived(said(x))}<Table.Row class="cursor-pointer" onclick={e=>{if(!(e.target as Element).closest('a'))go(toItem(x.id))}}><Table.Cell class="py-2.5"><span class="grid size-16 grid-rows-[minmax(0,1fr)] place-items-center overflow-hidden rounded-2xl bg-muted" data-photo={x.id}><LinkPhoto src={x.photos.length?photo(x.photos[0],true):''} title={x.title} class={[data.fill?'object-cover':'object-contain',lit===x.id&&'invisible']} words="text-lg"/></span></Table.Cell><Table.Cell class="px-3 font-semibold whitespace-normal"><a href={toItem(x.id)}>{x.title}</a>{#if x.notes}<span class="block text-sm font-normal whitespace-pre-line text-muted-foreground">{x.notes}</span>{/if}</Table.Cell>{#each labels as l (l)}<Table.Cell class="px-3 whitespace-pre tabular-nums">{say.get(l)??''}</Table.Cell>{/each}</Table.Row>{/each}
     </Table.Body></Table.Root></div>
     <ul class="grid gap-3 md:hidden">{#each list.slice(0,limit) as x,i (x.id)}<li><LinkCard {x} look="table" fill={data.fill} {photo} lit={false} late={i%3}/></li>{/each}</ul>
    {:else}
     <ul class={['grid',look==='list'?'gap-3 sm:gap-4 xl:grid-cols-2':look==='photos'?'grid-cols-2 gap-x-3 gap-y-7 sm:gap-x-5 md:grid-cols-3 xl:grid-cols-4':'grid-cols-2 gap-x-3 gap-y-8 sm:gap-x-6 sm:gap-y-11 md:grid-cols-3']}>{#each list.slice(0,limit) as x,i (x.id)}<li animate:flip={flipped()}><LinkCard {x} {look} fill={data.fill} {photo} lit={lit===x.id} late={i%(look==='list'?2:look==='photos'?4:3)}/></li>{/each}</ul>
    {/if}
    {#if list.length>limit}{#key limit}<div class="h-px" {@attach more}></div>{/key}{/if}
   </section>
  </div>
 {/if}
 </main>

 <footer class="bg-muted text-sm">
  <div class="mx-auto grid max-w-7xl gap-10 px-4 pt-12 pb-28 sm:px-6 md:grid-cols-[minmax(0,1.4fr)_minmax(0,1fr)_minmax(0,1fr)]">
   <div class="grid content-start gap-2"><p class="text-xl font-semibold tracking-[-0.02em]" translate="no">{data.business.name}</p>{#if reach.address}<p class="max-w-[28em] leading-relaxed whitespace-pre-line text-muted-foreground" translate="no">{reach.address}</p>{/if}<p class="text-muted-foreground">This page is always up to date.</p></div>
   <nav class="grid content-start justify-items-start" aria-label="Pages, again">{@render links('py-1.5 text-muted-foreground transition-colors hover:text-foreground')}</nav>
   <div class="grid content-start justify-items-start" translate="no">
    {#each socials as [name,href] (name)}<a {href} class="py-1.5 text-muted-foreground transition-colors hover:text-foreground" target="_blank" rel="noopener noreferrer">{name}</a>{/each}
    <div class="-ml-2.5 mt-2 flex flex-wrap gap-1">{#each languages as l (l.code)}<Button variant="ghost" size="sm" class={['rounded-full',lang.code===l.code?'bg-background':'text-muted-foreground']} aria-pressed={lang.code===l.code} onclick={()=>void setLang(l.code).catch(()=>{/* stays as it is */})}>{l.name}</Button>{/each}</div>
   </div>
  </div>
 </footer>
 {#if reach.whatsapp&&at.view!=='contact'}<Button size="lg" class="lk-come fixed right-4 bottom-[calc(1rem+env(safe-area-inset-bottom,0px))] z-20 h-14 rounded-full px-6 text-base shadow-xl shadow-black/15 active:scale-95 max-sm:size-14 max-sm:p-0 sm:right-6 sm:bottom-6" style="--n:10" aria-label="Ask on WhatsApp" href={hello} target="_blank" rel="noopener noreferrer"><MessageCircle class="size-6"/><span class="max-sm:hidden">Ask on WhatsApp</span></Button>{/if}
 <Sheet.Root bind:open={menu}><Sheet.Content side="top" class="h-dvh gap-2 px-6 pt-16 backdrop-blur-2xl data-[side=top]:h-dvh"><Sheet.Title class="sr-only">Menu</Sheet.Title>
  <nav class="grid content-start" aria-label="Pages">{@render links('lk-come py-3 text-[2rem] leading-tight font-semibold tracking-[-0.03em] break-words aria-[current=page]:text-muted-foreground [&:nth-child(2)]:[--n:1] [&:nth-child(3)]:[--n:2] [&:nth-child(4)]:[--n:3] [&:nth-child(5)]:[--n:4] [&:nth-child(n+6)]:[--n:5]')}</nav>
 </Sheet.Content></Sheet.Root>
 <LinkProduct x={open} place={open?list.indexOf(open):-1} count={list.length} {photo} url={open?`${location.origin}${home}${toItem(open.id)}`:''} business={data.business.name} whatsapp={reach.whatsapp} phone={reach.phone} {flying} {close} {turn}/>
{/if}
</div>
