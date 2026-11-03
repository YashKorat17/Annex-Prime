<script lang="ts">
 import { onMount } from 'svelte';
 import { BadgeCheck, CircleCheck, ClipboardList, Gem, Minus, PackageSearch, Search, ShoppingBag, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import * as Dialog from '$lib/components/ui/dialog';
 import { pub } from '$lib/api';
 import { go } from '$lib/router.svelte';
 import { grams, indianStates, money, percent, whenLabel, type LinkPage, type ShopProduct, type Visitor, type WebBuyer } from '$lib/types';
 import { patterns, title, upper, validEmail, validGSTIN, validPhone } from '$lib/validate';
 import Frame from './Frame.svelte';
 import Closed from './Closed.svelte';
 // A shopping link: the products its owner chose, showing only what they allowed, and an order form. A known customer signs in with the ID
 // they were given, an AnnexPrime business with its own account, and anyone else fills in their details; the team decides who a new buyer is.
 let {token}:{token:string}=$props();
 type CartLine={productId:string;name:string;touchBps:number;weightMg:number;pieces:number;note:string};
 type Placed={code:string;track:string};
 // Public keys this page by its token, so the token cannot change while it is open.
 const cartKey=(()=>`annexprime-cart-${token}`)(),ordersKey=(()=>`annexprime-orders-${token}`)();
 function read<T>(key:string,empty:T):T{try{return JSON.parse(localStorage.getItem(key)||'null')??empty}catch{return empty}}
 const keep=(key:string,value:unknown)=>{try{localStorage.setItem(key,JSON.stringify(value))}catch{/* no storage: it lasts this visit */}};
 let page=$state<LinkPage|null>(null);let closed=$state('');
 let query=$state('');let shelf=$state('');
 let cart=$state<CartLine[]>(read(cartKey,[]));let orders=$state<Placed[]>(read(ordersKey,[]));
 let product=$state<ShopProduct|null>(null);let photo=$state(0);let touch=$state(0);let weight=$state('');let pieces=$state('');let lineNote=$state('');
 let basket=$state(false);let placed=$state<Placed|null>(null);let busy=$state(false);let error=$state('');
 let way=$state<'new'|'customer'|'annex'>('new');let login=$state('');let password=$state('');let visitor=$state<Visitor|null>(null);
 const noBuyer=():WebBuyer=>({name:'',business:'',phone:'',email:'',address:'',city:'',state:'',gstin:''});
 let buyer=$state(noBuyer());let note=$state('');
 onMount(()=>{pub<LinkPage>(`/links/${token}?view=1`).then(r=>{page=r.data;if(r.data.visitor)welcome(r.data.visitor)}).catch(e=>closed=(e as Error).message)});
 function welcome(v:Visitor){visitor=v;buyer={...noBuyer(),...v.buyer};way=v.way}
 let products=$derived(page?.products??[]);
 let shelves=$derived([...new Set(products.map(p=>p.group||p.category||'').filter(Boolean))].sort());
 let shown=$derived.by(()=>{const q=query.trim().toLowerCase();return products.filter(p=>(!shelf||(p.group||p.category)===shelf)&&(!q||[p.name,p.code,p.category,p.group].filter(Boolean).join(' ').toLowerCase().includes(q)))});
 const shows=(field:string)=>!!page?.show?.includes(field);
 const image=(id:string)=>`/api/public/links/${token}/images/${id}`;
 let totalMg=$derived(cart.reduce((s,l)=>s+l.weightMg,0));
 function pick(p:ShopProduct){product=p;photo=0;touch=p.touches?.[0]?.touchBps??0;weight='';pieces='';lineNote=''}
 function add(e:SubmitEvent){e.preventDefault();if(!product)return;const weightMg=Math.round(Number(weight)*1000);if(!(weightMg>=1)){toast.error('Enter the weight you want, in grams');return}
  cart.push({productId:product.id,name:product.name,touchBps:touch,weightMg,pieces:Math.max(Math.round(Number(pieces)||0),0),note:lineNote.trim()});keep(cartKey,cart);toast.success(`${product.name} added to your order`);product=null}
 function remove(i:number){cart.splice(i,1);keep(cartKey,cart)}
 async function signIn(e:SubmitEvent){e.preventDefault();busy=true;error='';try{const r=await pub<Visitor>(`/links/${token}/sign-in`,'POST',{way,login,password});welcome(r.data);password='';toast.success(r.message)}catch(err){error=(err as Error).message}finally{busy=false}}
 async function signOut(){busy=true;error='';try{await pub('/links/x/sign-out','POST',{});visitor=null;buyer=noBuyer();way='new'}catch(err){error=(err as Error).message}finally{busy=false}}
 async function submit(e:SubmitEvent){e.preventDefault();error='';
  if(!validPhone(buyer.phone.trim())){error='Enter a valid phone number.';return}
  if(buyer.email&&!validEmail(buyer.email.trim())){error='Enter a valid email, or leave it blank.';return}
  if(!validGSTIN(buyer.gstin.trim())){error='Enter a valid 15-character GSTIN, or leave it blank.';return}
  busy=true;try{const r=await pub<Placed>(`/links/${token}/orders`,'POST',{buyer,note,lines:cart.map(l=>({productId:l.productId,touchBps:l.touchBps,weightMg:l.weightMg,pieces:l.pieces,note:l.note}))});
   placed=r.data;orders=[r.data,...orders].slice(0,20);keep(ordersKey,orders);cart=[];keep(cartKey,[]);note=''}catch(err){error=(err as Error).message}finally{busy=false}}
 const matchWords=(v:Visitor)=>v.way==='customer'?`Signed in as ${v.name}. Your order goes on your account.`:v.match==='annex'?`Matched to your account with ${page?.seller.name}.`:v.match==='gstin'?`Signed in as ${v.name}. ${page?.seller.name} will confirm your account.`:`Signed in as ${v.name}. You are new to ${page?.seller.name}, who will add you.`;
</script>

{#if closed}<Closed message={closed}/>
{:else if !page}<div class="grid min-h-dvh place-items-center"><span class="label">Loading…</span></div>
{:else}
<Frame {token} {page}>
 <div class="grid gap-4 pb-20">
  <div class="flex flex-wrap items-end justify-between gap-3">
   <div><h2 class="text-lg font-semibold">{page.name}</h2><p class="label">{products.length} product{products.length===1?'':'s'}{page.metal?` · ${page.metal}`:''}{page.expiresAt?` · open until ${whenLabel(page.expiresAt)}`:''}</p></div>
   {#if orders.length}<details class="relative"><summary class="flex cursor-pointer list-none items-center gap-1.5 rounded-md border px-3 py-1.5 font-medium hover:bg-muted [&::-webkit-details-marker]:hidden"><ClipboardList class="size-4"/>My orders</summary>
    <ul class="absolute right-0 z-10 mt-1 grid w-56 gap-0.5 rounded-md border bg-white p-1 shadow-lg">{#each orders as o (o.track)}<li><a class="block rounded px-2.5 py-1.5 hover:bg-muted" href={`/t/${o.track}`}>{o.code}</a></li>{/each}</ul></details>{/if}
  </div>
  <div class="relative"><Search class="text-muted-foreground absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" aria-label="Search products" placeholder="Search products…" bind:value={query}/></div>
  {#if shelves.length>1}<div class="flex gap-1.5 overflow-x-auto pb-1" role="group" aria-label="Filter by group">
   {#each ['',...shelves] as s (s)}<button type="button" class={['shrink-0 rounded-full border px-3 py-1 text-sm',shelf===s?'border-black bg-black text-white':'hover:bg-muted']} aria-pressed={shelf===s} onclick={()=>shelf=s}>{s||'All'}</button>{/each}
  </div>{/if}
  {#if shown.length}<ul class="grid grid-cols-2 gap-3 md:grid-cols-3 lg:grid-cols-4">
   {#each shown as p (p.id)}<li><button type="button" class="grid h-full w-full content-start overflow-hidden rounded-lg border bg-white text-left transition-shadow hover:shadow-md focus-visible:ring-3 focus-visible:ring-ring/30 focus-visible:outline-none" onclick={()=>pick(p)}>
    <span class="grid aspect-square place-items-center bg-muted">{#if p.images?.length}<img src={image(p.images[0])} alt={p.name} loading="lazy" class="size-full object-cover"/>{:else}<Gem class="text-muted-foreground size-8"/>{/if}</span>
    <span class="grid gap-0.5 p-2.5"><span class="font-medium break-words">{p.name}</span>
     {#if p.code||p.purity}<span class="label">{[p.code,p.purity].filter(Boolean).join(' · ')}</span>{/if}
     {#if p.saleRatePaise}<span class="tabular-nums">{money(p.saleRatePaise)} / g</span>{/if}
     {#if p.available!==undefined}<span class={['text-xs',p.available?'text-muted-foreground':'text-destructive']}>{p.available?'In stock':'Made to order'}</span>{/if}</span>
   </button></li>{/each}
  </ul>
  {:else}<div class="grid justify-items-center gap-2 py-16 text-center"><PackageSearch class="text-muted-foreground size-8"/><p class="label">{products.length?'No products match your search.':'There are no products on this link yet.'}</p></div>{/if}
 </div>
 {#if cart.length}<div class="fixed inset-x-0 bottom-0 z-20 border-t bg-white/95 p-3 backdrop-blur"><div class="mx-auto flex max-w-5xl items-center justify-between gap-3"><span><span class="font-semibold">{cart.length} item{cart.length===1?'':'s'}</span> <span class="label">· {grams(totalMg)}</span></span><Button onclick={()=>{basket=true;error=''}}><ShoppingBag data-icon="inline-start"/>View order</Button></div></div>{/if}
</Frame>

<Dialog.Root open={!!product} onOpenChange={o=>{if(!o)product=null}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg">{#if product}
 <Dialog.Header><Dialog.Title>{product.name}</Dialog.Title><Dialog.Description>{[product.code,product.category,product.group].filter(Boolean).join(' · ')||'Choose how much you want.'}</Dialog.Description></Dialog.Header>
 {#if product.images?.length}<div class="grid gap-2"><img src={image(product.images[photo])} alt={product.name} class="aspect-square w-full rounded-md bg-muted object-contain"/>{#if product.images.length>1}<div class="flex gap-1.5 overflow-x-auto">{#each product.images as id,i (id)}<button type="button" class={['size-14 shrink-0 overflow-hidden rounded border-2',i===photo?'border-black':'border-transparent']} aria-label={`Photo ${i+1}`} onclick={()=>photo=i}><img src={image(id)} alt="" class="size-full object-cover"/></button>{/each}</div>{/if}</div>{/if}
 {#if product.purity||product.saleRatePaise||product.wastageBps||product.weightMg||product.hsn||product.taxBps}<dl class="facts">
  {#if product.purity}<div><dt>Purity</dt><dd>{product.purity}</dd></div>{/if}
  {#if product.saleRatePaise}<div><dt>Sale rate</dt><dd>{money(product.saleRatePaise)} / g</dd></div>{/if}
  {#if product.wastageBps}<div><dt>Wastage</dt><dd>{percent(product.wastageBps)}</dd></div>{/if}
  {#if product.weightMg}<div><dt>In stock</dt><dd>{grams(product.weightMg)}</dd></div>{/if}
  {#if product.hsn}<div><dt>HSN</dt><dd>{product.hsn}</dd></div>{/if}
  {#if product.taxBps}<div><dt>GST</dt><dd>{percent(product.taxBps)}</dd></div>{/if}
 </dl>{/if}
 {#if product.notes}<p class="whitespace-pre-wrap">{product.notes}</p>{/if}
 <form class="grid gap-3" onsubmit={add}>
  {#if product.touches?.length}<label class="field"><span class="label">Touch</span><select class="select" bind:value={touch}>{#each product.touches as t (t.touchBps)}<option value={t.touchBps}>{percent(t.touchBps)}{t.weightMg?` · ${grams(t.weightMg)}`:''}</option>{/each}</select></label>{/if}
  <div class="grid grid-cols-2 gap-3"><label class="field"><span class="label">Weight (g)</span><Input bind:value={weight} type="number" min="0.001" step="0.001" inputmode="decimal" required/></label><label class="field"><span class="label">Pieces (optional)</span><Input bind:value={pieces} type="number" min="0" step="1" inputmode="numeric"/></label></div>
  <label class="field"><span class="label">Note (optional)</span><Input bind:value={lineNote} maxlength={300} placeholder="Size, design or length"/></label>
  <Button type="submit"><ShoppingBag data-icon="inline-start"/>Add to order</Button>
 </form>
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={basket}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-xl">
 {#if placed}
  <div class="grid justify-items-center gap-3 py-4 text-center">
   <CircleCheck class="size-10"/><Dialog.Title>Order {placed.code} placed</Dialog.Title>
   <Dialog.Description>{page.seller.name} will check it and confirm. No payment or stock has been taken yet.</Dialog.Description>
   <Button onclick={()=>{const t=placed!.track;placed=null;basket=false;go(`/t/${t}`)}}>Track this order</Button>
   <p class="label">Keep the tracking page's address. Anyone holding it can see this order.</p>
  </div>
 {:else}
  <Dialog.Header><Dialog.Title>Your order</Dialog.Title><Dialog.Description>{page.seller.name} confirms the final price before anything is charged.</Dialog.Description></Dialog.Header>
  <ul class="grid gap-1.5">{#each cart as l,i (i)}<li class="flex items-start justify-between gap-3 rounded-md border px-3 py-2"><div class="min-w-0"><div class="font-medium break-words">{l.name}</div><div class="label">{grams(l.weightMg)}{l.touchBps?` · ${percent(l.touchBps)}`:''}{l.pieces?` · ${l.pieces} pcs`:''}</div>{#if l.note}<div class="label break-words">{l.note}</div>{/if}</div><Button variant="ghost" size="icon" aria-label={`Remove ${l.name}`} onclick={()=>remove(i)}><Trash2/></Button></li>{:else}<li class="label flex items-center gap-1.5"><Minus class="size-4"/>Nothing here yet.</li>{/each}</ul>
  {#if visitor}
   <div class="flex items-start justify-between gap-3 rounded-md bg-muted px-3 py-2"><p class="flex items-start gap-2">{#if visitor.way==='customer'||visitor.match==='annex'}<BadgeCheck class="mt-0.5 size-4 shrink-0"/>{/if}<span>{matchWords(visitor)}</span></p><Button variant="ghost" size="sm" disabled={busy} onclick={signOut}>Sign out</Button></div>
  {:else}
   <div class="flex flex-wrap gap-1.5" role="radiogroup" aria-label="How to order">{#each [['new','New customer'],['customer','I have a customer ID'],['annex','I use AnnexPrime']] as [value,label] (value)}<label class="choice"><input type="radio" class="sr-only" name="way" {value} bind:group={way}/>{label}</label>{/each}</div>
   {#if way!=='new'}<form class="grid gap-3" onsubmit={signIn}>
    <p class="label">{way==='customer'?`Use the user ID and password ${page.seller.name} gave you.`:'Your AnnexPrime account signs you in here only. It opens nothing else, and the business never sees your password.'}</p>
    <label class="field"><span class="label">{way==='customer'?'User ID':'Email or username'}</span><Input bind:value={login} required maxlength={254} autocapitalize="none" autocomplete="username"/></label>
    <label class="field"><span class="label">Password</span><Input bind:value={password} type="password" required maxlength={72} autocomplete="current-password"/></label>
    {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
    <Button type="submit" variant="outline" disabled={busy}>{busy?'Checking…':'Sign in'}</Button>
   </form>{/if}
  {/if}
  {#if way==='new'||visitor}<form class="grid gap-3" onsubmit={submit}>
   <div class="grid-form">
    <label class="field"><span class="label">Your name</span><Input bind:value={buyer.name} required minlength={2} maxlength={100} oninput={title} autocomplete="name"/></label>
    <label class="field"><span class="label">Business name (optional)</span><Input bind:value={buyer.business} maxlength={160} oninput={title} autocomplete="organization"/></label>
    <label class="field"><span class="label">Phone</span><Input bind:value={buyer.phone} type="tel" required pattern={patterns.phone} autocomplete="tel"/></label>
    <label class="field"><span class="label">Email (optional)</span><Input bind:value={buyer.email} type="email" maxlength={254} autocomplete="email"/></label>
    <label class="field sm:col-span-2"><span class="label">Address</span><Input bind:value={buyer.address} maxlength={500} autocomplete="street-address"/></label>
    <label class="field"><span class="label">City</span><Input bind:value={buyer.city} maxlength={80} oninput={title} autocomplete="address-level2"/></label>
    <label class="field"><span class="label">State</span><select class="select" bind:value={buyer.state}><option value="">Choose…</option>{#each indianStates as s (s)}<option>{s}</option>{/each}</select></label>
    <label class="field sm:col-span-2"><span class="label">GSTIN (optional)</span><Input bind:value={buyer.gstin} maxlength={15} oninput={upper}/></label>
    <label class="field sm:col-span-2"><span class="label">Note for the business (optional)</span><Textarea bind:value={note} rows={2} maxlength={1000}/></label>
   </div>
   {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
   <Button type="submit" size="lg" disabled={busy||!cart.length}>{busy?'Placing…':'Place order'}</Button>
   <p class="label">Your details go only to {page.seller.name}, to handle this order.</p>
  </form>{/if}
 {/if}
</Dialog.Content></Dialog.Root>
{/if}
