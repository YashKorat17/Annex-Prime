<script lang="ts">
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { onMount } from 'svelte';
 import { Tabs } from 'bits-ui';
 import QRCode from 'qrcode';
 import { BadgeCheck, Cloud, Copy, ExternalLink, FolderOpen, Pause, Pencil, Play, Plus, QrCode, RefreshCw, Trash2, TriangleAlert, Users, Wallet } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import TableMenu from './TableMenu.svelte';
 import * as Alert from '$lib/components/ui/alert';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import Status from './Status.svelte';
 import Combobox from './Combobox.svelte';
 import LinkForm from './LinkForm.svelte';
 import PayLinks from './PayLinks.svelte';
 import LinkComments from './LinkComments.svelte';
 import ShopCustomers from './ShopCustomers.svelte';
 import { api, type Reply } from '$lib/api';
 import { route, go } from '$lib/router.svelte';
 import { canWrite, dateLabel, grams, linkPath, linkState, matchLabels, money, percent, verifiedMatch, whenLabel, type Link, type WebOrder } from '$lib/types';
 import { domain } from '$lib/site';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Links: pages shared with people outside the company, and the orders that came in on them. The open tab is in the address, as in Settings.
 let {store,role}:{store:WorkspaceStore;role:string}=$props();
 let canLink=$derived(canWrite(role,'links'));let canOrder=$derived(canWrite(role,'orders'));let canPay=$derived(canWrite(role,'payments'));
 // Payment links (PayLinks.svelte): asking a customer for money, paid by PhonePe or straight to the bank account.
 let tabs=$derived([...(canLink?['shop','customer']:[]),...(canPay?['pay']:[]),...(canOrder?['orders']:[]),...(canLink?['comments']:[])]);
 let tab=$derived(tabs.includes(route.query.get('tab')??'')?route.query.get('tab')!:tabs[0]??'');
 let error=$state('');let loading=$state(true);let busy=$state(false);
 let form=$state<{type:'shop'|'customer';link?:Link}|null>(null);let shared=$state<{link:Link;password:string}|null>(null);
 let code=$state<{link:Link;src:string}|null>(null);let moving=$state<Link|null>(null);let removing=$state<Link|null>(null);
 // A shop's own accounts (ShopCustomers.svelte), kept in the shop's own database.
 let people=$state<Link|null>(null);
 let order=$state<WebOrder|null>(null);let customerId=$state('');let asNew=$state(false);let touches=$state<(number|undefined)[]>([]);let weights=$state<(number|undefined)[]>([]);let refusing=$state(false);let reason=$state('');
 // Asking for payment of an accepted order: a payment link for the amount, shown on the buyer's tracking page too.
 let asking=$state(false);let askRupees=$state<number|undefined>();
 // Shopping links are from before AnnexOne Cloud (v1.33): they keep their orders; a shop is now a cloud site (/cloud).
 const siteLabel=(_l:Link)=>'Made before AnnexOne Cloud';
 onMount(()=>{Promise.all([canLink?store.loadLinks():null,canOrder?store.loadWebOrders():null]).catch(e=>error=(e as Error).message).finally(()=>loading=false)});
 let shops=$derived(store.links.filter(l=>l.type==='shop'));let accounts=$derived(store.links.filter(l=>l.type==='customer'));
 let waiting=$derived(store.webOrders.filter(w=>w.status==='new').length);
 // Web orders added up: how many came in, how many wait for an answer, what was paid online and what the live ones are worth.
 let orderSums=$derived(store.webOrders.reduce((t,w)=>{t.all++;if(w.status==='new')t.waiting++;if(w.pay?.state==='paid'){t.paid+=w.pay.amountPaise;t.paidCount++}if(w.status!=='rejected'&&w.status!=='unpaid')t.value+=w.totalPaise??0;return t},{all:0,waiting:0,paid:0,paidCount:0,value:0}));
 let customers=$derived(store.records.filter(r=>r.kind==='customers').map(c=>({value:c.id,label:c.name,hint:c.phones[0]||c.code,text:[c.name,c.businessName,c.code,...c.phones].join(' ')})));
 // On this machine or its own network, a link opens only for people on the same network.
 const localOnly=/^(localhost$|127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/.test(location.hostname);
 // A shop with its own web address is shared at <slug>.<DOMAIN>, served like this app (same scheme and port); /w/<token>/ keeps working too.
 const url=(l:Link)=>l.slug&&domain?`${location.protocol}//${l.slug}.${domain}${location.port&&`:${location.port}`}`:location.origin+linkPath(l);
 async function copy(text:string,words='Link copied'){try{await navigator.clipboard.writeText(text);toast.success(words)}catch{toast.error('Copying is blocked in this browser. Select the text and copy it.')}}
 async function showCode(l:Link){code={link:l,src:await QRCode.toDataURL(url(l),{width:320,margin:2})}}
 async function act(call:()=>Promise<{message:string}>){busy=true;try{toast.success((await call()).message)}catch(e){toast.error((e as Error).message)}finally{busy=false}}
 function saved(l:Link,password:string){const made=!form?.link;form=null;if(made||password)shared={link:l,password};else toast.success(`${l.name} saved`)}
 let message=$derived(shared?(shared.link.type==='customer'?`Your account with ${store.company.name}:\n${url(shared.link)}\nUser ID: ${shared.link.login}\n${shared.password?`Password: ${shared.password}\n`:''}Keep these private.`:url(shared.link)):'');
 function openOrder(w:WebOrder){order=w;asNew=!w.customerId;customerId=w.customerId;touches=w.lines.map(()=>undefined);weights=w.lines.map(()=>undefined);refusing=false;reason='';asking=false;askRupees=w.totalPaise&&w.pay?.state!=='paid'?w.totalPaise/100:undefined}
 async function ask(){if(!order||!askRupees)return;const o=order;busy=true;try{const r=await api<Reply<{code:string}>>('/paylinks','POST',{webOrderId:o.id,amountPaise:Math.round(askRupees*100),days:7});toast.success(`${r.message}: it shows on the buyer's tracking page. Share it from Payment links.`);asking=false}catch(e){toast.error((e as Error).message)}finally{busy=false}}
 async function accept(){if(!order)return;const o=order;busy=true;try{const reply=await store.acceptWebOrder(o.id,asNew?'':customerId,o.lines.map((_,i)=>Math.round((touches[i]??0)*100)),o.lines.map((_,i)=>Math.round((weights[i]??0)*1000)));toast.success(reply.message);order=null;go(`/orders/${reply.data.id}`)}catch(e){toast.error((e as Error).message)}finally{busy=false}}
 async function reject(){if(!order)return;const o=order;await act(()=>store.rejectWebOrder(o.id,reason));order=null}
 const stateOf=(w:WebOrder)=>w.orderStatus||w.status;
 // Right-click a link or a web order (long-press on a phone) for what its buttons do.
 const linkMenu=(l:Link)=>[{label:'Copy link',icon:Copy,run:()=>copy(url(l))},{label:'Open',icon:ExternalLink,run:()=>window.open(url(l),'_blank','noopener')},{label:'QR code',icon:QrCode,run:()=>showCode(l)},...(l.type==='shop'?[{label:'Shop accounts',icon:Users,run:()=>people=l}]:[]),{label:'Edit',icon:Pencil,run:()=>form={type:l.type,link:l},separator:true},{label:l.active?'Pause':'Turn on',icon:l.active?Pause:Play,disabled:busy,run:()=>act(()=>store.setLink(l.id,{active:!l.active}))},{label:'New address',icon:RefreshCw,run:()=>moving=l},{label:'Delete',icon:Trash2,danger:true,separator:true,run:()=>removing=l}];
 const orderMenu=(w:WebOrder)=>[{label:'Open',icon:FolderOpen,run:()=>openOrder(w)}];
</script>

{#snippet rows(list:Link[],customer:boolean)}
 <!-- Phones: a card per link; tablets and wider: the table. -->
 {#if list.length}<TableMenu rows={list} menu={linkMenu} class="grid gap-2 md:hidden">{#each list as l,i (l.id)}<article class="record-card" data-menu={i}>
  <div class="flex items-start justify-between gap-3"><div class="min-w-0"><div class="truncate font-semibold">{l.name}</div><div class="label truncate">{customer?`User ID ${l.login} · ${l.customerName}`:siteLabel(l)}</div></div><Status value={linkState(l)}/></div>
  <div class="flex items-center justify-between gap-2"><span class="label">{l.expiresAt?`Ends ${whenLabel(l.expiresAt)}`:'No end'} · {l.views} opened{customer?'':` · ${l.orders} orders`}</span>
   <div class="flex shrink-0 gap-0.5"><Button variant="ghost" size="icon-sm" aria-label={`Copy ${l.name}`} onclick={()=>copy(url(l))}><Copy/></Button><Button variant="ghost" size="icon-sm" aria-label={`Open ${l.name}`} href={url(l)} target="_blank" rel="noopener"><ExternalLink/></Button><Button variant="ghost" size="icon-sm" aria-label={`QR code of ${l.name}`} onclick={()=>showCode(l)}><QrCode/></Button><Button variant="ghost" size="icon-sm" aria-label={`Edit ${l.name}`} onclick={()=>form={type:l.type,link:l}}><Pencil/></Button></div></div>
 </article>{/each}</TableMenu>{/if}
 <TableMenu rows={list} menu={linkMenu} class={`overflow-x-auto rounded-lg border px-2${list.length?' max-md:hidden':''}`}>{#if list.length}<Table.Root class="data-table w-full"><thead><tr><th>Link</th>{#if customer}<th>Customer</th>{/if}<th>Status</th><th>Ends</th><th class="num">Opened</th>{#if !customer}<th class="num">Orders</th>{/if}<th class="text-right">Actions</th></tr></thead><tbody>
  {#each list as l,i (l.id)}<tr data-menu={i}>
   <td><div class="font-medium">{l.name}</div><div class="label">{customer?`User ID ${l.login}`:siteLabel(l)}</div></td>
   {#if customer}<td>{l.customerName}</td>{/if}
   <td><Status value={linkState(l)}/></td>
   <td class="whitespace-nowrap">{l.expiresAt?whenLabel(l.expiresAt):'No end'}</td>
   <td class="num">{l.views}</td>{#if !customer}<td class="num">{l.orders}</td>{/if}
   <td><div class="flex justify-end gap-1">
    <Button variant="ghost" size="icon" title="Copy link" aria-label={`Copy ${l.name}`} onclick={()=>copy(url(l))}><Copy/></Button>
    <Button variant="ghost" size="icon" title="Open" aria-label={`Open ${l.name}`} href={url(l)} target="_blank" rel="noopener"><ExternalLink/></Button>
    <Button variant="ghost" size="icon" title="QR code" aria-label={`QR code of ${l.name}`} onclick={()=>showCode(l)}><QrCode/></Button>
    {#if !customer}<Button variant="ghost" size="icon" title="Shop accounts" aria-label={`Shop accounts of ${l.name}`} onclick={()=>people=l}><Users/></Button>{/if}
    <Button variant="ghost" size="icon" title="Edit" aria-label={`Edit ${l.name}`} onclick={()=>form={type:l.type,link:l}}><Pencil/></Button>
    <Button variant="ghost" size="icon" title={l.active?'Pause':'Turn on'} aria-label={`${l.active?'Pause':'Turn on'} ${l.name}`} disabled={busy} onclick={()=>act(()=>store.setLink(l.id,{active:!l.active}))}>{#if l.active}<Pause/>{:else}<Play/>{/if}</Button>
    <Button variant="ghost" size="icon" title="New address" aria-label={`New address for ${l.name}`} onclick={()=>moving=l}><RefreshCw/></Button>
    <Button variant="ghost" size="icon" title="Delete" aria-label={`Delete ${l.name}`} onclick={()=>removing=l}><Trash2/></Button>
   </div></td>
  </tr>{/each}
 </tbody></Table.Root>{:else}<p class="label px-2 py-8 text-center">{loading?'Loading…':customer?'No customer links yet. Give a customer their own ID and password to see their account.':'No shopping links from before AnnexOne Cloud.'}</p>{/if}</TableMenu>
{/snippet}

{#if !tabs.length}<p>Your role does not allow this.</p>
{:else}
<div class="grid gap-3">
 <p class="label">Share products and take orders, give a customer their own account, or ask for a payment. Each link has its own end time, and you can pause or cancel it at any moment.</p>
 {#if localOnly}<Alert.Root><TriangleAlert/><Alert.Title>Customers cannot reach this address</Alert.Title><Alert.Description>This app is open at {location.host}, which works only on your own network. Links copied here will not open for customers elsewhere until the app has a public web address.</Alert.Description></Alert.Root>{/if}
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
 <Tabs.Root value={tab} onValueChange={v=>go(`/links?tab=${v}`,true)} class="grid gap-3">
  <Tabs.List class="flex gap-1 overflow-x-auto overflow-y-hidden border-b" aria-label="Links">
   {#each [['shop',`Shopping links (${shops.length})`],['customer',`Customer links (${accounts.length})`],['pay','Payment links'],['orders',`Web orders${waiting?` (${waiting} new)`:''}`],['comments','Comments']].filter(([value])=>tabs.includes(value)) as [value,label] (value)}<Tabs.Trigger {value} class="-mb-px shrink-0 border-b-2 border-transparent px-3 py-2 text-sm font-medium text-muted-foreground hover:text-black data-[state=active]:border-black data-[state=active]:text-black">{label}</Tabs.Trigger>{/each}
  </Tabs.List>
  <Tabs.Content value="shop" class="grid gap-3">
   <div class="flex flex-wrap items-center justify-between gap-3 rounded-xl border bg-gradient-to-br from-zinc-50 to-white p-4"><div class="flex items-start gap-3"><span class="grid size-9 shrink-0 place-items-center rounded-lg bg-zinc-950 text-white"><Cloud class="size-4"/></span><div><p class="font-medium">Your shop is now a website on AnnexOne Cloud</p><p class="label">Build it in Next.js, SvelteKit or AnnexOne Desktop's builder, with its own orders and payments; it reads your public products from AnnexOne. Shopping links made before keep their orders here.</p></div></div><Button href="/cloud"><Cloud data-icon="inline-start"/>Open Cloud</Button></div>
   {#if shops.length}{@render rows(shops,false)}{/if}
  </Tabs.Content>
  <Tabs.Content value="customer" class="grid gap-3"><div class="flex justify-end"><Button onclick={()=>form={type:'customer'}}><Plus data-icon="inline-start"/>New customer link</Button></div>{@render rows(accounts,true)}</Tabs.Content>
  <Tabs.Content value="pay" class="grid gap-3">{#if tab==='pay'}<PayLinks {store}/>{/if}</Tabs.Content>
  <Tabs.Content value="comments" class="grid gap-3">{#if tab==='comments'}<LinkComments/>{/if}</Tabs.Content>
  <Tabs.Content value="orders" class="grid gap-3">
   <div class="grid grid-cols-2 gap-2 lg:grid-cols-4" aria-label="Web orders in figures">
    {#each [['Orders',String(orderSums.all),'From your shopping links'],['Waiting for you',String(orderSums.waiting),'Accept or reject them'],['Paid online',money(orderSums.paid),`${orderSums.paidCount} order${orderSums.paidCount===1?'':'s'} on PhonePe`],['Order value',money(orderSums.value),'Priced orders not turned down']] as [label,value,note] (label)}<div class="grid gap-0.5 rounded-lg border bg-white p-3"><span class="label">{label}</span><span use:fit class="text-lg font-semibold tabular-nums">{value}</span><span class="label">{note}</span></div>{/each}
   </div>
   {#if store.webOrders.length}<TableMenu rows={store.webOrders} menu={orderMenu} class="grid gap-2 md:hidden">{#each store.webOrders as w,i (w.id)}<article class="record-card" data-menu={i}>
    <button type="button" class="flex items-start justify-between gap-3 text-left after:absolute after:inset-0" onclick={()=>openOrder(w)}><span class="min-w-0"><span class="block font-semibold">{w.code}{w.orderCode?` · ${w.orderCode}`:''}</span><span class="label flex items-center gap-1">{#if verifiedMatch(w.match)}<BadgeCheck class="size-3.5 shrink-0"/>{/if}<span class="truncate">{w.buyer.name} · {w.buyer.phone}</span></span></span><Status value={stateOf(w)}/></button>
    <div class="flex items-center justify-between gap-2 text-sm"><span class="label truncate">{w.linkName} · {dateLabel(w.createdAt)}</span><span class="shrink-0 tabular-nums">{w.kind==='retail'?money(w.totalPaise??0):grams(w.lines.reduce((s,l)=>s+l.weightMg,0))}{#if w.pay}<span class="label"> · {w.pay.state==='paid'?'Paid online':w.pay.state==='refunded'?'Refunded':'Not paid'}</span>{/if}</span></div>
   </article>{/each}</TableMenu>{/if}
   <TableMenu rows={store.webOrders} menu={orderMenu} class={`overflow-x-auto rounded-lg border px-2${store.webOrders.length?' max-md:hidden':''}`}>{#if store.webOrders.length}<Table.Root class="data-table w-full"><thead><tr><th>Order</th><th>Buyer</th><th>Link</th><th>Date</th><th class="num">Amount / weight</th><th>Status</th></tr></thead><tbody>
   {#each store.webOrders as w,i (w.id)}<tr data-menu={i}><td><Button variant="link" class="h-auto p-0 text-left font-medium text-foreground" onclick={()=>openOrder(w)}>{w.code}</Button>{#if w.orderCode}<div class="label">{w.orderCode}</div>{/if}</td><td><div class="flex items-center gap-1.5 font-medium">{#if verifiedMatch(w.match)}<BadgeCheck class="size-4 shrink-0" aria-label="Verified"/>{/if}{w.buyer.name}</div><div class="label">{w.buyer.phone}</div></td><td>{w.linkName}</td><td class="whitespace-nowrap">{dateLabel(w.createdAt)}</td><td class="num">{w.kind==='retail'?money(w.totalPaise??0):grams(w.lines.reduce((s,l)=>s+l.weightMg,0))}{#if w.pay}<div class="label text-xs">{w.pay.state==='paid'?'Paid online':w.pay.state==='refunded'?'Refunded':'Online, not paid'}</div>{/if}</td><td><Status value={stateOf(w)}/></td></tr>{/each}
  </tbody></Table.Root>{:else}<p class="label px-2 py-8 text-center">{loading?'Loading…':'Orders placed on your shopping links wait here for you to accept or reject.'}</p>{/if}</TableMenu></Tabs.Content>
 </Tabs.Root>
</div>
{/if}

<Dialog.Root open={!!form} onOpenChange={o=>{if(!o)form=null}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl">{#if form}
 <Dialog.Header><Dialog.Title>{form.link?`Edit ${form.link.name}`:form.type==='shop'?'New shopping link':'New customer link'}</Dialog.Title><Dialog.Description>{form.type==='shop'?'Choose the products, what customers see of them, and how long the link stays open.':'One customer sees their own invoices, payments and balance, after signing in.'}</Dialog.Description></Dialog.Header>
 {#key form.link?.id ?? form.type}<LinkForm {store} type={form.type} link={form.link} done={saved}/>{/key}
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!shared} onOpenChange={o=>{if(!o)shared=null}}><Dialog.Content class="sm:max-w-lg">{#if shared}
 <Dialog.Header><Dialog.Title>Share {shared.link.name}</Dialog.Title><Dialog.Description>{shared.password?'Copy this now: the password cannot be shown again.':'Send this to your customers.'}</Dialog.Description></Dialog.Header>
 <pre class="rounded-md bg-muted p-3 text-sm whitespace-pre-wrap break-all">{message}</pre>
 <Button onclick={()=>copy(message,'Copied')}><Copy data-icon="inline-start"/>Copy</Button>
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!code} onOpenChange={o=>{if(!o)code=null}}><Dialog.Content class="sm:max-w-sm">{#if code}
 <Dialog.Header><Dialog.Title>{code.link.name}</Dialog.Title><Dialog.Description>Customers scan this to open the link.</Dialog.Description></Dialog.Header>
 <img src={code.src} alt={`QR code of ${code.link.name}`} class="mx-auto w-64"/>
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!moving} onOpenChange={o=>{if(!o)moving=null}}><Dialog.Content class="sm:max-w-md">{#if moving}{@const l=moving}
 <Dialog.Header><Dialog.Title>Give {l.name} a new address?</Dialog.Title><Dialog.Description>Use this if the link reached the wrong people. The old address stops opening at once, and you will need to send the new one out.</Dialog.Description></Dialog.Header>
 <Button disabled={busy} onclick={async()=>{await act(()=>store.setLink(l.id,{newAddress:true}));moving=null}}>Change the address</Button>
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!people} onOpenChange={o=>{if(!o)people=null}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl">{#if people}
 <Dialog.Header><Dialog.Title>Shop accounts of {people.name}</Dialog.Title><Dialog.Description>Buyers who signed up on this shop's site. They are kept in the shop's own database and sign in on this shop only.</Dialog.Description></Dialog.Header>
 {#key people.id}<ShopCustomers link={people}/>{/key}
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!removing} onOpenChange={o=>{if(!o)removing=null}}><Dialog.Content class="sm:max-w-md">{#if removing}{@const l=removing}
 <Dialog.Header><Dialog.Title>Delete {l.name}?</Dialog.Title><Dialog.Description>Its address stops opening for good. Orders already placed on it stay, with their tracking pages.{l.type==='shop'?' Its shop accounts are deleted with it.':''} To stop it for now, pause it instead.</Dialog.Description></Dialog.Header>
 <Button variant="destructive" disabled={busy} onclick={async()=>{await act(()=>store.deleteLink(l.id));removing=null}}>Delete link</Button>
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!order} onOpenChange={o=>{if(!o)order=null}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl">{#if order}{@const o=order}
 <Dialog.Header><Dialog.Title>{o.code}</Dialog.Title><Dialog.Description>{o.kind==='retail'?'Retail':'Wholesale'} · {o.metal} · {o.linkName} · {whenLabel(o.createdAt)}</Dialog.Description></Dialog.Header>
 {#if o.pay}<p class={['flex flex-wrap items-center justify-between gap-2 rounded-md px-3 py-2',o.pay.state==='paid'?'bg-emerald-50 text-emerald-900':'bg-muted']}><span class="flex items-center gap-2"><Wallet class="size-4"/>{o.pay.state==='paid'?`Paid online on PhonePe${o.pay.paid?.at?` · ${whenLabel(o.pay.paid.at)}`:''}. AnnexOne pays your share to your account (Settings → Payments).`:o.pay.state==='refunded'?'Paid online, then refunded to the buyer.':'The buyer chose to pay online and has not paid yet. Accept once it is paid.'}</span><span class="font-semibold tabular-nums">{money(o.pay.amountPaise)}</span></p>{/if}
 {#if o.match}<p class={['flex items-center gap-2 rounded-md px-3 py-2',verifiedMatch(o.match)?'bg-black text-white':'bg-muted']}>{#if verifiedMatch(o.match)}<BadgeCheck class="size-4 shrink-0"/>{/if}<span>{matchLabels[o.match]}{o.annexName?` as ${o.annexName}`:''}{o.customerName?`: ${o.customerName}`:''}</span></p>{/if}
 <dl class="facts"><div><dt>Name</dt><dd>{o.buyer.name}</dd></div>{#if o.buyer.business}<div><dt>Business</dt><dd>{o.buyer.business}</dd></div>{/if}<div><dt>Phone</dt><dd>{o.buyer.phone}</dd></div>{#if o.buyer.email}<div><dt>Email</dt><dd>{o.buyer.email}</dd></div>{/if}{#if o.buyer.address||o.buyer.city}<div><dt>Address</dt><dd>{[o.buyer.address,o.buyer.city,o.buyer.state].filter(Boolean).join(', ')}</dd></div>{/if}{#if o.buyer.gstin}<div><dt>GSTIN</dt><dd>{o.buyer.gstin}</dd></div>{/if}</dl>
 <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Product</th><th class="num">Weight</th><th class="num">Pieces</th><th>Touch</th>{#if o.lines.some(l=>l.pricePaise)}<th class="num">Price</th>{/if}</tr></thead><tbody>
  {#each o.lines as l,i (i)}<tr><td><div class="font-medium">{l.name}</div>{#if l.variant}<div class="label">{l.variant}</div>{/if}{#if l.note}<div class="label">{l.note}</div>{/if}</td><td class="num">{#if o.status==='new'&&!l.weightMg}<Input class="w-28" type="number" min="0.001" step="0.001" aria-label={`Weight of ${l.name}, grams`} placeholder="Grams" bind:value={weights[i]}/>{:else}{grams(l.weightMg)}{/if}</td><td class="num">{l.pieces||'—'}</td><td>{#if o.status==='new'&&!l.touchBps}<Input class="w-28" type="number" min="0.01" max="100" step="0.01" aria-label={`Touch of ${l.name}`} placeholder="Most stock" bind:value={touches[i]}/>{:else if l.touchBps}{percent(l.touchBps)}{:else}—{/if}</td>{#if o.lines.some(x=>x.pricePaise)}<td class="num">{#if l.pricePaise}{money(l.pricePaise)} × {l.pieces}<div class="font-medium">{money(l.amountPaise??0)}</div>{:else}—{/if}</td>{/if}</tr>{/each}
 </tbody></Table.Root></div>
 {#if o.totalPaise}<p class="sum-row font-semibold"><span>{o.kind==='retail'?'Total':'Priced lines, about'}</span><span class="tabular-nums">{money(o.totalPaise)}</span></p>{/if}
 {#if o.note}<div><div class="label">Their note</div><p class="whitespace-pre-wrap">{o.note}</p></div>{/if}
 {#if o.status==='new'||o.status==='unpaid'}
  {#if refusing||o.status==='unpaid'}<label class="field"><span class="label">Reason, shown to the buyer (optional)</span><Input bind:value={reason} maxlength={300}/></label><div class="flex justify-end gap-2"><Button variant="ghost" onclick={()=>refusing=false}>Back</Button><Button variant="destructive" disabled={busy} onclick={reject}>{o.pay?.state==='paid'?'Reject and refund':'Reject order'}</Button></div>
  {:else}
   <div class="grid gap-2 rounded-md border p-3">
    <ToggleGroup.Root type="single" variant="outline" size="sm" value={asNew ? 'new' : 'existing'} onValueChange={v => { if (v) asNew = v === 'new'; }} aria-label="Customer"><ToggleGroup.Item value="existing" class="px-3">Existing customer</ToggleGroup.Item><ToggleGroup.Item value="new" class="px-3">New customer from these details</ToggleGroup.Item></ToggleGroup.Root>
    {#if !asNew}<Combobox options={customers} bind:value={customerId} label="Customer" placeholder="Search customers…"/>{/if}
    <p class="label">{o.kind==='retail'?"Accepting makes an order at the buyer's prices a piece (GST included). Lines without a weight take one from the stock's weight a piece, or the weight typed above. It moves no stock until invoiced.":"Accepting makes an order with the product's sale wastage and no labour rate, as a line added by hand. Add rates on the order. It moves no stock until invoiced."}</p>
   </div>
   <div class="flex justify-end gap-2"><Button variant="outline" onclick={()=>refusing=true}>Reject</Button><Button disabled={busy||(!asNew&&!customerId)} onclick={accept}>Accept order</Button></div>
  {/if}
 {:else if o.orderId}<div class="flex flex-wrap gap-2"><Button variant="outline" href={`/orders/${o.orderId}`} onclick={()=>order=null}>Open {o.orderCode}</Button>{#if canPay&&o.pay?.state!=='paid'}<Button variant="outline" onclick={()=>asking=!asking}><Wallet data-icon="inline-start"/>Ask for payment</Button>{/if}</div>
  {#if asking}<form class="flex flex-wrap items-end gap-2 rounded-md border p-3" onsubmit={e=>{e.preventDefault();void ask()}}><label class="field"><span class="label">Amount (₹), on a payment link the buyer sees on their tracking page</span><Input type="number" min="1" step="0.01" required bind:value={askRupees}/></label><Button type="submit" disabled={busy||!askRupees}>Make payment link</Button></form>{/if}
 {:else if o.reason}<p class="rounded-md bg-muted px-3 py-2">Rejected: {o.reason}</p>{/if}
{/if}</Dialog.Content></Dialog.Root>
