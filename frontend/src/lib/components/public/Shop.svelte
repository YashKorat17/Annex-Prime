<script lang="ts">
 import StatePicker from '../StatePicker.svelte';
 import { onMount, untrack } from 'svelte';
 import { ArrowLeft, BadgeCheck, CircleCheck, ClipboardList, ExternalLink, Gem, LifeBuoy, Mail, MapPin, MessageCircle, Minus, PackageSearch, Phone, Plus, Search, Send, ShoppingBag, SlidersHorizontal, Star, Trash2, Wallet, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import { pub } from '$lib/api';
 import { route, go } from '$lib/router.svelte';
 import { dateLabel, grams, stateOf, money, percent, whenLabel, type LinkComment, type LinkPage, type MyOrder, type ShopProduct, type Visitor, type WebBuyer } from '$lib/types';
 import Status from '../Status.svelte';
 import { patterns, title, upper, validEmail, validGSTIN, validPhone } from '$lib/validate';
 import { Magnifier } from '$lib/components/ui/magnifier';
 import { visible } from '$lib/sell/visible';
 import { at, unitLabel, unitPaise, type Variant } from '$lib/sell/types';
 import Frame from './Frame.svelte';
 import Closed from './Closed.svelte';
 // A shopping link, as the business's own small website, under base (/s/<token>, or '' on its own web address): the products with
 // search and filters, /p/<id> one product, /cart the order and its form, /orders the orders placed from this browser, /about and
 // /contact. token is what the API knows it by, its token or its slug. Only what the owner allowed shows of a product. A known customer
 // signs in with the ID they were given, an AnnexOne business with its own account, and anyone else fills in their details; the team
 // decides who a new buyer is. A retail link sells pieces at a price each, paid online on PhonePe (through AnnexOne) or later; a
 // wholesale link takes weights and touches, and the business confirms the price. The shop's home is laid out by category, and a
 // product's page carries buyers' comments.
 let {token,base}:{token:string;base:string}=$props();
 type CartLine={productId:string;name:string;variantId?:string;variant?:string;pricePaise?:number;touchBps:number;weightMg:number;pieces:number;note:string};
 type Placed={code:string;track:string;redirectUrl?:string};
 // Public keys this page by its token, so the token cannot change while it is open.
 const cartKey=(()=>`annexprime-cart-${token}`)(),ordersKey=(()=>`annexprime-orders-${token}`)();
 function read<T>(key:string,empty:T):T{try{return JSON.parse(localStorage.getItem(key)||'null')??empty}catch{return empty}}
 const keep=(key:string,value:unknown)=>{try{localStorage.setItem(key,JSON.stringify(value))}catch{/* no storage: it lasts this visit */}};
 let page=$state<LinkPage|null>(null);let closed=$state('');
 let cart=$state<CartLine[]>(read(cartKey,[]));let orders=$state<Placed[]>(read(ordersKey,[]));
 let photo=$state(0);let touch=$state(0);let weight=$state('');let pieces=$state('');let lineNote=$state('');
 // The variant picked on a product's page ('' none), and on a retail link the pieces wanted.
 let chosen=$state('');let qty=$state(1);
 // A product's variant fills the order: on wholesale its touch (when on offer), one piece's weight times the least order, and its
 // name; on retail it is the piece bought, from its least order.
 function pickVariant(v:Variant){chosen=v.id;const n=Math.max(1,v.minQty||1);if(retail){qty=Math.max(qty,n);return}if(v.touchBps&&product?.touches?.some(t=>t.touchBps===v.touchBps))touch=v.touchBps;if(v.weightMg)weight=String(v.weightMg*n/1000);pieces=String(n)}
 let placed=$state<Placed|null>(null);let busy=$state(false);let error=$state('');
 let way=$state<'new'|'customer'|'annex'>('new');let login=$state('');let password=$state('');let visitor=$state<Visitor|null>(null);
 const noBuyer=():WebBuyer=>({name:'',business:'',phone:'',email:'',address:'',city:'',state:'',gstin:''});
 let buyer=$state(noBuyer());let note=$state('');
 // Live stock: an order placed on any page, or a change in the shop's books, reloads the products here at once,
 // so no visitor orders what another just took. Bursts of changes reload once.
 onMount(()=>{pub<LinkPage>(`/links/${token}?view=1`).then(r=>{page=r.data;if(r.data.visitor)welcome(r.data.visitor)}).catch(e=>closed=(e as Error).message);
  const live=new EventSource(`/api/public/links/${token}/live`);let wait:ReturnType<typeof setTimeout>|undefined;
  live.onmessage=()=>{clearTimeout(wait);wait=setTimeout(()=>void pub<LinkPage>(`/links/${token}`).then(r=>{page=r.data}).catch(e=>closed=(e as Error).message),400)};
  return()=>{clearTimeout(wait);live.close()}});
 function welcome(v:Visitor){visitor=v;buyer={...noBuyer(),...v.buyer};way=v.way}
 let home=$derived(base||'/');
 let parts=$derived(route.path.slice(base.length).split('/').filter(Boolean));
 let sub=$derived(parts[0]??'');
 let products=$derived(page?.products??[]);
 const shows=(field:string)=>!!page?.show?.includes(field);
 // small: the photo's small copy, for the grid; a product's own page shows the full photo.
 const image=(id:string,small=false)=>`/api/public/links/${token}/images/${id}${small?'?size=thumb':''}`;
 let retail=$derived(page?.kind==='retail');
 let count=$derived(retail?cart.reduce((s,l)=>s+l.pieces,0):cart.length);
 let totalMg=$derived(cart.reduce((s,l)=>s+l.weightMg,0));
 // What the order costs: on retail every line has a price a piece; on wholesale only lines of a priced variant do (an estimate).
 let totalPaise=$derived(cart.reduce((s,l)=>s+(l.pricePaise??0)*Math.max(l.pieces,0),0));
 // A product's price on a retail link: its own a piece, else its lowest variant's ("from").
 const lowest=(p:ShopProduct)=>Math.min(...(p.variants??[]).map(v=>v.pricePaise).filter(x=>x>0));
 const priceOf=(p:ShopProduct)=>retail?(p.pricePaise||(Number.isFinite(lowest(p))?lowest(p):0)):(p.saleRatePaise??0);
 // How a retail order is paid: what the link takes now (online needs AnnexOne's PhonePe on).
 let payWays=$derived(page?.pay??[]);let payWay=$state<'online'|'later'>('online');
 $effect(()=>{if(payWays.length&&!payWays.includes(payWay))payWay=payWays[0]});

 // Search and filters. They live here, not in the address, so they stay while a visitor opens a product and comes back.
 let query=$state('');let groups=$state<string[]>([]);let categories=$state<string[]>([]);let purities=$state<string[]>([]);
 let trending=$state(false);let topSelling=$state(false);
 let inStock=$state(false);let minRate=$state<number|undefined>();let maxRate=$state<number|undefined>();let sort=$state('featured');let filtersOpen=$state(false);
 // The values a filter offers, A to Z, with how many products have each.
 const facet=(values:(string|undefined)[])=>{const m=new Map<string,number>();for(const v of values)if(v)m.set(v,(m.get(v)??0)+1);return [...m].sort((a,b)=>a[0].localeCompare(b[0],undefined,{numeric:true}))};
 let groupFacet=$derived(facet(products.map(p=>p.group)));
 let categoryFacet=$derived(facet(products.map(p=>p.category)));
 let purityFacet=$derived(facet(products.map(p=>p.purity)));
 // Top trending and Top selling: the products the server placed from the business's sales (Trending the last 30 days).
 let trendingCount=$derived(products.filter(p=>p.trending).length);let sellingCount=$derived(products.filter(p=>p.selling).length);
 const flip=(list:string[],v:string,on:boolean)=>on?[...list,v]:list.filter(x=>x!==v);
 const words=(p:ShopProduct)=>[p.name,p.code,p.category,p.group,p.purity,p.notes].filter(Boolean).join(' ').toLowerCase();
 const rank=(n?:number)=>n||Number.MAX_SAFE_INTEGER;
 const sorts:Record<string,[string,(a:ShopProduct,b:ShopProduct)=>number]>={
  trending:['Top trending',(a,b)=>rank(a.trending)-rank(b.trending)],selling:['Top selling',(a,b)=>rank(a.selling)-rank(b.selling)],
  name:['Name, A to Z',(a,b)=>a.name.localeCompare(b.name)],nameDesc:['Name, Z to A',(a,b)=>b.name.localeCompare(a.name)],
  rate:['Price, low to high',(a,b)=>priceOf(a)-priceOf(b)],rateDesc:['Price, high to low',(a,b)=>priceOf(b)-priceOf(a)],
  weight:['Most in stock',(a,b)=>(b.weightMg??0)-(a.weightMg??0)],
 };
 // A sort shows only when the link has what it sorts by.
 let sortOptions=$derived.by(()=>{const priced=retail||shows('rate');const has:Record<string,boolean>={trending:trendingCount>0,selling:sellingCount>0,rate:priced,rateDesc:priced,weight:shows('weight')&&!retail};
  return Object.entries(sorts).filter(([k])=>has[k]??true)});
 // The grid draws a page of products at a time, and the next as its end scrolls near: photos load only for what is drawn.
 let drawn=$state(24);
 let shown=$derived.by(()=>{const q=query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const rows=products.filter(p=>q.every(w=>words(p).includes(w))&&(!groups.length||groups.includes(p.group??''))&&(!categories.length||categories.includes(p.category??''))&&(!purities.length||purities.includes(p.purity??''))
   &&(!trending||!!p.trending)&&(!topSelling||!!p.selling)&&(!inStock||!!p.available)&&(minRate==null||priceOf(p)>=minRate*100)&&(maxRate==null||priceOf(p)<=maxRate*100));
  // Featured with Top trending or Top selling on shows them in their place.
  const by=sorts[sort]?.[1]??(trending?sorts.trending[1]:topSelling?sorts.selling[1]:undefined);
  return by?[...rows].sort(by):rows});
 let chips=$derived([
  ...groups.map(v=>({label:v,drop:()=>groups=groups.filter(x=>x!==v)})),...categories.map(v=>({label:v,drop:()=>categories=categories.filter(x=>x!==v)})),
  ...(trending?[{label:'Top trending',drop:()=>trending=false}]:[]),...(topSelling?[{label:'Top selling',drop:()=>topSelling=false}]:[]),
  ...purities.map(v=>({label:v,drop:()=>purities=purities.filter(x=>x!==v)})),
  ...(inStock?[{label:'In stock',drop:()=>inStock=false}]:[]),...(minRate!=null||maxRate!=null?[{label:`₹${minRate??0} to ${maxRate!=null?`₹${maxRate}`:'any'}${retail?'':' / g'}`,drop:()=>{minRate=undefined;maxRate=undefined}}]:[]),
 ]);
 function clearAll(){groups=[];categories=[];purities=[];trending=false;topSelling=false;inStock=false;minRate=undefined;maxRate=undefined;query=''}
 // The home page by category: each category a row of its products, while nothing is searched, filtered or sorted.
 let byCategory=$derived(!query.trim()&&!chips.length&&sort==='featured'&&categoryFacet.length>1);
 const inCategory=(c:string)=>products.filter(p=>(p.category||'')===c);
 let uncategorised=$derived(products.filter(p=>!p.category));
 function openCategory(c:string){clearAll();if(c)categories=[c];scrollTo({top:0,behavior:'smooth'})}
 // From the About page: a collection opens the products filtered to it.
 function browse(group:string){clearAll();groups=[group];go(home)}

 // One product's page: a new product starts at its first photo and touch, with the order fields empty.
 let product=$derived(sub==='p'?products.find(p=>p.id===parts[1])??null:null);
 // Keyed by the product's ID: a live reload of the same product keeps what the visitor is typing.
 $effect(()=>{void product?.id;untrack(()=>{photo=0;touch=product?.touches?.[0]?.touchBps??0;weight='';pieces='';lineNote='';chosen='';qty=1;comment={name:comment.name,stars:0,text:''};void loadComments()})});
 // The piece picked on a retail product's page and its price; a product with variants needs one picked.
 let pick=$derived(product?.variants?.find(v=>v.id===chosen));
 let unit=$derived(retail&&product?(product.variants?.length?pick?.pricePaise??0:product.pricePaise??0):0);
 // What is left to order: the stock shown (at the chosen touch) less what this order already holds of it. Shown only when the link shows weight.
 let left=$derived(product&&shows('weight')?(touch?product.touches?.find(t=>t.touchBps===touch)?.weightMg??0:product.weightMg??0)-cart.filter(l=>l.productId===product!.id&&(!touch||l.touchBps===touch)).reduce((s,l)=>s+l.weightMg,0):undefined);
 let related=$derived(product?products.filter(p=>p.id!==product!.id&&(p.group||p.category)&&(p.group||p.category)===(product!.group||product!.category)).slice(0,4):[]);
 function addPieces(e:SubmitEvent){e.preventDefault();if(!product)return;
  if(product.variants?.length&&!pick){toast.error('Choose one of the options first');return}
  if(!(unit>0)){toast.error(`${product.name} has no price online. Contact ${page?.seller.name} for it.`);return}
  if(product.available===false){toast.error(`${product.name} is out of stock`);return}
  const n=Math.max(Math.round(qty)||1,pick?.minQty||1);const same=cart.find(l=>l.productId===product!.id&&(l.variantId??'')===(pick?.id??''));
  if(same)same.pieces+=n;else cart.push({productId:product.id,name:product.name,variantId:pick?.id,variant:pick?.name,pricePaise:unit,touchBps:0,weightMg:0,pieces:n,note:''});keep(cartKey,cart);
  toast.success(`${product.name} added to your cart`,{action:{label:'View cart',onClick:()=>go(`${base}/cart`)}});qty=1}
 function setPieces(i:number,n:number){cart[i].pieces=Math.max(1,Math.min(10000,Math.round(n)||1));keep(cartKey,cart)}
 function add(e:SubmitEvent){e.preventDefault();if(!product)return;const weightMg=Math.round(Number(weight)*1000);if(!(weightMg>=1)){toast.error('Enter the weight you want, in grams');return}
  if(product.available===false){toast.error(`${product.name} is out of stock`);return}
  if(left!==undefined&&weightMg>left){toast.error(left>0?`Only ${(left/1000).toFixed(3)} g of ${product.name} is left to order`:`${product.name} has no stock left to order`);return}
  const n=Math.max(Math.round(Number(pieces)||0),0);const priced=pick&&n?unitPaise(at(pick,n)):0;
  cart.push({productId:product.id,name:product.name,variantId:pick?.id,variant:pick?.name,pricePaise:priced||undefined,touchBps:touch,weightMg,pieces:n,note:lineNote.trim()});keep(cartKey,cart);
  toast.success(`${product.name} added to your order`,{action:{label:'View order',onClick:()=>go(`${base}/cart`)}});weight='';pieces='';lineNote=''}
 function remove(i:number){cart.splice(i,1);keep(cartKey,cart)}
 async function signIn(e:SubmitEvent){e.preventDefault();busy=true;error='';try{const r=await pub<Visitor>(`/links/${token}/sign-in`,'POST',{way,login,password});welcome(r.data);password='';toast.success(r.message)}catch(err){error=(err as Error).message}finally{busy=false}}
 async function signOut(){busy=true;error='';try{await pub('/links/x/sign-out','POST',{});visitor=null;buyer=noBuyer();way='new'}catch(err){error=(err as Error).message}finally{busy=false}}
 async function submit(e:SubmitEvent){e.preventDefault();error='';
  if(!validPhone(buyer.phone.trim())){error='Enter a valid phone number.';return}
  if(buyer.state&&!stateOf(buyer.state)){error='State: choose your state from the list.';return}
  if(buyer.email&&!validEmail(buyer.email.trim())){error='Enter a valid email with a supported domain (Gmail, Yahoo, Microsoft, anxme.in), or leave it blank.';return}
  if(!validGSTIN(buyer.gstin.trim())){error='Enter a valid 15-character GSTIN, or leave it blank.';return}
  busy=true;try{const r=await pub<Placed>(`/links/${token}/orders`,'POST',{buyer,note,pay:retail?payWay:'',lines:cart.map(l=>({productId:l.productId,variantId:l.variantId,touchBps:l.touchBps,weightMg:l.weightMg,pieces:l.pieces,note:l.note}))});
   orders=[{code:r.data.code,track:r.data.track},...orders].slice(0,30);keep(ordersKey,orders);cart=[];keep(cartKey,[]);note='';
   // Paying online: PhonePe opens, and comes back to the order's tracking page.
   if(r.data.redirectUrl){location.href=r.data.redirectUrl;return}
   placed=r.data}catch(err){error=(err as Error).message}finally{busy=false}}
 const matchWords=(v:Visitor)=>v.way==='customer'?`Signed in as ${v.name}. Your order goes on your account.`:v.match==='annex'?`Matched to your account with ${page?.seller.name}.`:v.match==='gstin'?`Signed in as ${v.name}. ${page?.seller.name} will confirm your account.`:`Signed in as ${v.name}. You are new to ${page?.seller.name}, who will add you.`;

 // Comments on the open product: newest first, with stars and the business's reply. A visitor leaves a name, stars and words.
 let comments=$state<LinkComment[]>([]);let comment=$state({name:'',stars:0,text:''});let commenting=$state(false);
 async function loadComments(){comments=[];if(!product||!page?.comments)return;const id=product.id;try{const r=await pub<LinkComment[]>(`/links/${token}/comments/${id}`);if(product?.id===id)comments=r.data}catch{/* the product page works without them */}}
 async function postComment(e:SubmitEvent){e.preventDefault();if(!product)return;commenting=true;try{const r=await pub<LinkComment>(`/links/${token}/comments/${product.id}`,'POST',comment);comments=[r.data,...comments];comment={name:comment.name,stars:0,text:''};toast.success(r.message)}catch(err){toast.error((err as Error).message)}finally{commenting=false}}
 const starsLabel=(tenths:number)=>(tenths/10).toFixed(1).replace(/\.0$/,'');
 // My orders: those placed from this browser, and a signed-in visitor's own, as the server has them now.
 let mine=$state<MyOrder[]|null>(null);
 async function loadMine(){try{mine=(await pub<MyOrder[]>(`/links/${token}/my-orders`,'POST',{tracks:orders.map(o=>o.track)})).data}catch{mine=null}}
 $effect(()=>{if(sub==='orders'){void visitor;untrack(()=>void loadMine())}});
 const payWords:Record<string,string>={pending:'Payment pending',paid:'Paid online',failed:'Payment failed',refunded:'Refunded'};

 // Contact us: a message is a customer care report to this business, followed at its own private address.
 const contactTopics=[['other','A question'],['order','An order'],['bill','An invoice or balance'],['payment','A payment']];
 let message=$state({topic:'other',name:'',phone:'',email:'',text:''});let sent=$state('');
 async function contact(e:SubmitEvent){e.preventDefault();error='';
  if(!message.phone.trim()&&!message.email.trim()){error='Enter a phone number or an email, so we can reply.';return}
  if(message.phone.trim()&&!validPhone(message.phone.trim())){error='Enter a valid phone number.';return}
  if(message.email.trim()&&!validEmail(message.email.trim())){error='Enter a valid email with a supported domain (Gmail, Yahoo, Microsoft, anxme.in).';return}
  busy=true;try{sent=(await pub<{track:string}>('/care','POST',{...message,company:'',link:token})).data.track;message={topic:'other',name:'',phone:'',email:'',text:''}}catch(err){error=(err as Error).message}finally{busy=false}}
 // An Indian mobile number without its country code gets +91 for WhatsApp.
 const whatsapp=(phone:string)=>{const d=phone.replace(/\D/g,'');return `https://wa.me/${d.length===10?'91'+d:d}`};
 let place=$derived(page?[page.seller.city,page.seller.state].filter(Boolean).join(', '):'');
 let address=$derived(page?.seller.address?[page.seller.address,place,page.seller.pincode].filter(Boolean).join(', '):'');
 // Leaving a page clears its form message and the order-placed note.
 $effect(()=>{void sub;untrack(()=>{error='';if(sub!=='contact')sent='';if(sub!=='cart')placed=null})});
 $effect(()=>{void shown;drawn=24});
</script>

{#snippet card(p:ShopProduct)}
 <a href={`${base}/p/${p.id}`} class="group grid h-full content-start overflow-hidden rounded-lg border bg-white transition-shadow hover:shadow-md focus-visible:ring-3 focus-visible:ring-ring/30 focus-visible:outline-none">
  <span class="grid aspect-square place-items-center overflow-hidden bg-muted">{#if p.images?.length}<img src={image(p.images[0],true)} alt={p.name} loading="lazy" decoding="async" class="size-full object-cover transition-transform duration-300 group-hover:scale-105"/>{:else}<Gem class="text-muted-foreground size-8"/>{/if}</span>
  <span class="grid gap-0.5 p-3"><span class="font-medium break-words">{p.name}</span>
   {#if p.code||p.purity}<span class="label">{[p.code,p.purity].filter(Boolean).join(' · ')}</span>{/if}
   {#if retail}{#if priceOf(p)}<span class="font-semibold tabular-nums">{p.pricePaise?'':'From '}{money(priceOf(p))}</span>{:else}<span class="label">Price on request</span>{/if}
   {:else if p.saleRatePaise}<span class="tabular-nums">{money(p.saleRatePaise)} / g</span>{/if}
   {#if p.comments}<span class="label inline-flex items-center gap-1 text-xs">{#if p.stars}<Star class="size-3 fill-current"/>{starsLabel(p.stars)}{' · '}{/if}{p.comments} comment{p.comments===1?'':'s'}</span>{/if}
   {#if p.available!==undefined}<span class={['text-xs',p.available?'text-muted-foreground':'text-destructive']}>{p.available?'In stock':'Made to order'}</span>{/if}</span>
 </a>
{/snippet}
{#snippet checks(heading:string,options:[string,number][],chosen:string[],set:(v:string[])=>void,show:(v:string)=>string=v=>v)}
 {#if options.length>1}<div class="grid gap-1.5 border-t pt-4"><div class="text-sm font-semibold">{heading}</div>
  {#each options as [v,n] (v)}<label class="flex cursor-pointer items-center gap-2 rounded px-1 py-0.5 text-sm hover:bg-muted"><input type="checkbox" checked={chosen.includes(v)} onchange={e=>set(flip(chosen,v,e.currentTarget.checked))}/><span class="min-w-0 flex-1 truncate">{show(v)}</span><span class="label tabular-nums">{n}</span></label>{/each}
 </div>{/if}
{/snippet}
{#snippet back(label='Back to products')}<a href={home} class="label inline-flex items-center gap-1.5 justify-self-start hover:text-black"><ArrowLeft class="size-4"/>{label}</a>{/snippet}

{#if closed}<Closed message={closed}/>
{:else if !page}<div class="grid min-h-dvh place-items-center"><span class="label">Loading…</span></div>
{:else}
<Frame {token} {base} {page} banner={!sub} {count} bind:query>
 {#if !sub}
  <div class="grid gap-6 lg:grid-cols-[15rem_minmax(0,1fr)]">
   <aside class={['grid content-start gap-4 lg:sticky lg:top-32 lg:max-h-[calc(100dvh-9rem)] lg:overflow-y-auto lg:pr-1',!filtersOpen&&'max-lg:hidden']} aria-label="Filters">
    <div class="flex items-center justify-between gap-2"><h2 class="font-semibold">Filters</h2>{#if chips.length}<button type="button" class="label hover:text-black" onclick={clearAll}>Clear all</button>{/if}</div>
    {#if shows('available')}<label class="flex items-center gap-2 border-t pt-4 text-sm"><input type="checkbox" bind:checked={inStock}/>In stock only</label>{/if}
    {@render checks('Collection',groupFacet,groups,v=>groups=v)}
    {@render checks('Category',categoryFacet,categories,v=>categories=v)}
    {#if trendingCount||sellingCount}<div class="grid gap-1.5 border-t pt-4"><div class="text-sm font-semibold">Popular</div>
     {#if trendingCount}<label class="flex cursor-pointer items-center gap-2 rounded px-1 py-0.5 text-sm hover:bg-muted"><input type="checkbox" bind:checked={trending}/><span class="min-w-0 flex-1 truncate">Top trending</span><span class="label tabular-nums">{trendingCount}</span></label>{/if}
     {#if sellingCount}<label class="flex cursor-pointer items-center gap-2 rounded px-1 py-0.5 text-sm hover:bg-muted"><input type="checkbox" bind:checked={topSelling}/><span class="min-w-0 flex-1 truncate">Top selling</span><span class="label tabular-nums">{sellingCount}</span></label>{/if}
    </div>{/if}
    {@render checks('Purity',purityFacet,purities,v=>purities=v)}
    {#if shows('rate')||retail}<div class="grid gap-1.5 border-t pt-4"><div class="text-sm font-semibold">{retail?'Price (₹ a piece)':'Rate (₹ a gram)'}</div><div class="flex items-center gap-2"><Input type="number" min="0" inputmode="decimal" aria-label="Lowest rate" placeholder="Min" bind:value={minRate}/><span class="label">to</span><Input type="number" min="0" inputmode="decimal" aria-label="Highest rate" placeholder="Max" bind:value={maxRate}/></div></div>{/if}
    {#if !groupFacet.length&&!categoryFacet.length&&!purityFacet.length&&!trendingCount&&!sellingCount&&!shows('rate')&&!retail&&!shows('available')}<p class="label border-t pt-4">Search by name above.</p>{/if}
   </aside>
   <div class="grid min-w-0 content-start gap-4">
    <div class="flex flex-wrap items-end justify-between gap-3">
     <div><h1 class="text-xl font-semibold">{page.name}</h1><p class="label">{shown.length===products.length?`${products.length} product${products.length===1?'':'s'}`:`${shown.length} of ${products.length} products`}{page.metal?` · ${page.metal}`:''}{page.expiresAt?` · open until ${whenLabel(page.expiresAt)}`:''}</p></div>
     <div class="flex items-center gap-2">
      <Button variant="outline" class="lg:hidden" aria-expanded={filtersOpen} onclick={()=>filtersOpen=!filtersOpen}><SlidersHorizontal data-icon="inline-start"/>Filters{chips.length?` (${chips.length})`:''}</Button>
      <label class="flex items-center gap-2"><span class="label hidden sm:inline">Sort</span><select class="select w-auto" bind:value={sort}><option value="featured">Featured</option>{#each sortOptions as [value,[label]] (value)}<option {value}>{label}</option>{/each}</select></label>
     </div>
    </div>
    <div class="relative md:hidden"><Search class="text-muted-foreground pointer-events-none absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" aria-label="Search products" placeholder="Search products…" bind:value={query}/></div>
    {#if categoryFacet.length>1}<nav class="no-scrollbar -mx-1 flex gap-1.5 overflow-x-auto px-1 pb-1" aria-label="Categories">
     <button type="button" class={['shrink-0 rounded-full border px-3 py-1 text-sm',!categories.length?'border-black bg-black text-white':'hover:bg-muted']} onclick={()=>openCategory('')}>All</button>
     {#each categoryFacet as [c,n] (c)}<button type="button" class={['shrink-0 rounded-full border px-3 py-1 text-sm',categories.length===1&&categories[0]===c?'border-black bg-black text-white':'hover:bg-muted']} onclick={()=>openCategory(c)}>{c} <span class="opacity-60 tabular-nums">{n}</span></button>{/each}
    </nav>{/if}
    {#if chips.length}<div class="flex flex-wrap gap-1.5">{#each chips as c (c.label)}<button type="button" class="inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-xs hover:bg-muted" aria-label={`Remove filter ${c.label}`} onclick={c.drop}>{c.label}<X class="size-3"/></button>{/each}</div>{/if}
    {#if byCategory}
     {#each [...categoryFacet.map(([c])=>c),...(uncategorised.length?['']:[])] as c (c)}{@const list=c?inCategory(c):uncategorised}
      <section class="grid gap-3" aria-label={c||'More products'}>
       <div class="flex items-end justify-between gap-3 border-b pb-1.5"><h2 class="text-lg font-semibold">{c||'More products'} <span class="label text-sm font-normal tabular-nums">{list.length}</span></h2>{#if c&&list.length>4}<button type="button" class="label text-sm hover:text-black" onclick={()=>openCategory(c)}>See all</button>{/if}</div>
       <ul class="grid grid-cols-2 gap-3 md:grid-cols-3 xl:grid-cols-4">{#each list.slice(0,c?8:24) as p (p.id)}<li>{@render card(p)}</li>{/each}</ul>
      </section>
     {/each}
    {:else if shown.length}<ul class="grid grid-cols-2 gap-3 md:grid-cols-3 xl:grid-cols-4">{#each shown.slice(0,drawn) as p (p.id)}<li>{@render card(p)}</li>{/each}</ul>
     {#if drawn<shown.length}{#key drawn}<div use:visible={{fn:()=>drawn+=24}} class="h-8" aria-hidden="true"></div>{/key}{/if}
    {:else}<div class="grid justify-items-center gap-2 py-16 text-center"><PackageSearch class="text-muted-foreground size-8"/><p class="label">{products.length?'No products match your search or filters.':'There are no products here yet.'}</p>{#if chips.length||query}<Button variant="outline" size="sm" onclick={clearAll}>Clear search and filters</Button>{/if}</div>{/if}
   </div>
  </div>

 {:else if sub==='p'}
  {#if product}
   <div class="grid gap-6">
    {@render back()}
    <div class="grid gap-6 md:grid-cols-2 md:gap-10">
     <div class="grid content-start gap-2">
      {#if product.images?.length}{#key product.images[photo]}<Magnifier src={image(product.images[photo])} alt={product.name} class="aspect-square w-full overflow-hidden rounded-lg border bg-muted"/>{/key}
       {#if product.images.length>1}<div class="no-scrollbar flex gap-2 overflow-x-auto">{#each product.images as id,i (id)}<button type="button" class={['size-16 shrink-0 overflow-hidden rounded-md border-2',i===photo?'border-black':'border-transparent']} aria-label={`Photo ${i+1}`} onclick={()=>photo=i}><img src={image(id,true)} loading="lazy" alt="" class="size-full object-cover"/></button>{/each}</div>{/if}
      {:else}<div class="grid aspect-square place-items-center rounded-lg border bg-muted"><Gem class="text-muted-foreground size-12"/></div>{/if}
     </div>
     <div class="grid content-start gap-4">
      <div><p class="label">{[product.group,product.category].filter(Boolean).join(' · ')}</p><h1 class="text-2xl font-semibold tracking-tight break-words">{product.name}</h1>{#if product.code}<p class="label">Code {product.code}</p>{/if}</div>
      {#if retail}<p class="text-2xl font-semibold tabular-nums">{#if unit}{money(unit)} <span class="label text-sm font-normal">a piece</span>{:else if priceOf(product)}{product.variants?.length?'From ':''}{money(priceOf(product))}{:else}<span class="label text-base font-normal">Price on request</span>{/if}</p>
      {:else if product.saleRatePaise}<p class="text-xl font-semibold tabular-nums">{money(product.saleRatePaise)} <span class="label text-sm font-normal">a gram</span></p>{/if}
      {#if product.comments}<a href="#comments" class="label inline-flex items-center gap-1 text-sm hover:text-black">{#if product.stars}<Star class="size-3.5 fill-current"/>{starsLabel(product.stars)}{' · '}{/if}{product.comments} comment{product.comments===1?'':'s'}</a>{/if}
      {#if product.available!==undefined}<p class={product.available?'':'text-destructive'}>{product.available?'In stock':'Made to order'}</p>{/if}
      {#if product.purity||product.wastageBps||product.weightMg||product.hsn||product.taxBps}<dl class="facts">
       {#if product.purity}<div><dt>Purity</dt><dd>{product.purity}</dd></div>{/if}
       {#if product.wastageBps}<div><dt>Wastage</dt><dd>{percent(product.wastageBps)}</dd></div>{/if}
       {#if product.weightMg}<div><dt>In stock</dt><dd>{grams(product.weightMg)}</dd></div>{/if}
       {#if product.hsn}<div><dt>HSN</dt><dd>{product.hsn}</dd></div>{/if}
       {#if product.taxBps}<div><dt>GST</dt><dd>{percent(product.taxBps)}</dd></div>{/if}
      </dl>{/if}
      {#if product.notes}<p class="whitespace-pre-wrap">{product.notes}</p>{/if}
      {#if product.variants?.length}<div class="grid gap-1.5"><span class="label">Choose from</span>
       <ul class="grid gap-1.5">{#each product.variants as v (v.id)}{@const each=unitPaise(v)}<li><button type="button" aria-pressed={chosen===v.id} class={['flex w-full items-center justify-between gap-3 rounded-lg border px-3 py-2 text-left hover:bg-muted',chosen===v.id&&'border-black ring-1 ring-black']} onclick={()=>pickVariant(v)}>
        <span class="min-w-0"><span class="block truncate font-medium">{v.name}</span><span class="label block">{[retail?'':v.inStock?'In stock':'Made to order',v.minQty>1?`at least ${v.minQty} pcs`:'',v.tiers?.length?'bulk prices':''].filter(Boolean).join(' · ')}</span></span>
        <span class="shrink-0 text-right font-semibold tabular-nums">{each?money(each):v.ratePaise?`${money(v.ratePaise)} / ${unitLabel(v.rateUnit)}`:'On request'}{#if each}<span class="label block font-normal">a piece</span>{/if}</span>
       </button></li>{/each}</ul>
      </div>{/if}
      {#if retail}<form class="grid gap-3 rounded-lg border p-4" onsubmit={addPieces}>
       <div class="flex flex-wrap items-end justify-between gap-3">
        <div class="field"><span class="label">Pieces{pick?.minQty&&pick.minQty>1?` (at least ${pick.minQty})`:''}</span>
         <div class="flex items-center gap-1"><Button type="button" variant="outline" size="icon" aria-label="One less" onclick={()=>qty=Math.max(1,qty-1)}><Minus/></Button><Input class="w-20 text-center" type="number" min={pick?.minQty||1} max="10000" step="1" inputmode="numeric" bind:value={qty}/><Button type="button" variant="outline" size="icon" aria-label="One more" onclick={()=>qty=Math.min(10000,qty+1)}><Plus/></Button></div></div>
        {#if unit}<div class="text-right"><div class="label">Total</div><div class="text-lg font-semibold tabular-nums">{money(unit*Math.max(qty||1,pick?.minQty||1))}</div></div>{/if}
       </div>
       <Button type="submit" size="lg" disabled={!priceOf(product)||product.available===false}><ShoppingBag data-icon="inline-start"/>{product.available===false?'Out of stock':priceOf(product)?'Add to cart':'Price on request'}</Button>
       <p class="label">{payWays.includes('online')?'Pay online with UPI, cards or net banking on PhonePe':'Pay '+page.seller.name+' after they confirm your order'}{payWays.includes('online')&&payWays.includes('later')?', or pay later':''}.</p>
      </form>
      {:else}<form class="grid gap-3 rounded-lg border p-4" onsubmit={add}>
       {#if product.touches?.length}<label class="field"><span class="label">Touch</span><select class="select" bind:value={touch}>{#each product.touches as t (t.touchBps)}<option value={t.touchBps}>{percent(t.touchBps)}{t.weightMg?` · ${grams(t.weightMg)}`:''}</option>{/each}</select></label>{/if}
       <div class="grid grid-cols-2 gap-3"><label class="field"><span class="label">Weight (g){#if left!==undefined} · {Math.max(left,0)/1000} g left{/if}</span><Input bind:value={weight} type="number" min="0.001" max={left!==undefined?Math.max(left,0)/1000:undefined} step="0.001" inputmode="decimal" required/></label><label class="field"><span class="label">Pieces (optional)</span><Input bind:value={pieces} type="number" min="0" step="1" inputmode="numeric"/></label></div>
       <label class="field"><span class="label">Note (optional)</span><Input bind:value={lineNote} maxlength={300} placeholder="Size, design or length"/></label>
       <Button type="submit" size="lg"><ShoppingBag data-icon="inline-start"/>Add to order</Button>
       <p class="label">{page.seller.name} confirms the final price before anything is charged.</p>
      </form>{/if}
     </div>
    </div>
    {#if product.blocks?.length}<section class="grid gap-4 border-t pt-6"><h2 class="font-semibold">About this product</h2>
     {#each product.blocks as b,i (i)}<div class={['grid gap-4',b.image&&'sm:grid-cols-[14rem_minmax(0,1fr)]']}>{#if b.image}<img src={image(b.image,true)} loading="lazy" alt="" class="aspect-square w-full rounded-lg border object-cover"/>{/if}{#if b.text}<p class="whitespace-pre-wrap">{b.text}</p>{/if}</div>{/each}
    </section>{/if}
    {#if page.comments}<section id="comments" class="grid gap-4 border-t pt-6"><h2 class="font-semibold">Comments{comments.length?` (${comments.length})`:''}</h2>
     <form class="grid gap-3 rounded-lg border p-4 md:grid-cols-[minmax(0,1fr)_minmax(0,2fr)]" onsubmit={postComment}>
      <div class="grid content-start gap-3">
       <label class="field"><span class="label">Your name</span><Input bind:value={comment.name} required minlength={2} maxlength={60} oninput={title} autocomplete="name"/></label>
       <div class="field"><span class="label">Stars (optional)</span><div class="flex gap-0.5" role="radiogroup" aria-label="Stars">{#each [1,2,3,4,5] as n (n)}<button type="button" role="radio" aria-checked={comment.stars===n} aria-label={`${n} star${n===1?'':'s'}`} class="rounded p-0.5 hover:bg-muted" onclick={()=>comment.stars=comment.stars===n?0:n}><Star class={['size-5',n<=comment.stars?'fill-current':'text-muted-foreground']}/></button>{/each}</div></div>
      </div>
      <div class="grid content-start gap-3"><label class="field"><span class="label">Comment</span><Textarea bind:value={comment.text} required minlength={3} maxlength={1000} rows={3} placeholder="What did you like, or what would you ask?"/></label>
       <Button type="submit" variant="outline" class="justify-self-start" disabled={commenting}><Send data-icon="inline-start"/>{commenting?'Posting…':'Post comment'}</Button></div>
     </form>
     {#if comments.length}<ul class="grid gap-3">{#each comments as m (m.id)}<li class="grid gap-1 rounded-lg border p-3">
      <div class="flex flex-wrap items-center gap-2"><span class="font-medium" translate="no">{m.name}</span>{#if m.verified}<BadgeCheck class="size-4" aria-label="Signed in"/>{/if}{#if m.stars}<span class="inline-flex" aria-label={`${m.stars} of 5 stars`}>{#each [1,2,3,4,5] as n (n)}<Star class={['size-3.5',n<=m.stars?'fill-current':'text-muted-foreground']}/>{/each}</span>{/if}<span class="label ml-auto text-xs">{dateLabel(m.at)}</span></div>
      <p class="whitespace-pre-wrap break-words" translate="no">{m.text}</p>
      {#if m.reply}<div class="mt-1 rounded-md bg-muted px-3 py-2 text-sm"><span class="font-medium">{page.seller.name}</span> <span class="whitespace-pre-wrap" translate="no">{m.reply}</span></div>{/if}
     </li>{/each}</ul>{:else}<p class="label">No comments yet. Be the first.</p>{/if}
    </section>{/if}
    {#if related.length}<section class="grid gap-3 border-t pt-6"><h2 class="font-semibold">More from {product.group||product.category}</h2><ul class="grid grid-cols-2 gap-3 md:grid-cols-4">{#each related as p (p.id)}<li>{@render card(p)}</li>{/each}</ul></section>{/if}
   </div>
  {:else}<div class="grid justify-items-center gap-3 py-16 text-center"><PackageSearch class="text-muted-foreground size-8"/><p>This product is no longer on this page.</p>{@render back()}</div>{/if}

 {:else if sub==='cart'}
  {#if placed}
   <div class="mx-auto grid max-w-md justify-items-center gap-3 py-10 text-center">
    <CircleCheck class="size-10"/><h1 class="text-xl font-semibold">Order {placed.code} placed</h1>
    <p class="text-muted-foreground">{page.seller.name} will check it and confirm.{retail?' Pay them when they ask.':' No payment or stock has been taken yet.'}</p>
    <div class="flex flex-wrap justify-center gap-2"><Button href={`/t/${placed.track}`}>Track this order</Button><Button variant="outline" href={home}>Keep shopping</Button></div>
    <p class="label">Keep the tracking page's address. Anyone holding it can see this order. It is also under My orders on this browser.</p>
   </div>
  {:else}
   <div class="grid gap-6">
    <div>{@render back('Keep shopping')}<h1 class="mt-2 text-xl font-semibold">{retail?'Your cart':'Your order'}</h1><p class="label">{#if retail}{count} piece{count===1?'':'s'}{count?` · ${money(totalPaise)}`:''}.{:else}{count} item{count===1?'':'s'}{count?` · ${grams(totalMg)}`:''}. {page.seller.name} confirms the final price before anything is charged.{/if}</p></div>
    <div class="grid items-start gap-6 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.1fr)]">
     <section class="grid gap-2 rounded-lg border p-4" aria-label="Items">
      {#each cart as l,i (i)}<div class="flex items-start justify-between gap-3 border-b pb-2 last:border-0 last:pb-0"><div class="min-w-0"><a href={`${base}/p/${l.productId}`} class="font-medium break-words hover:underline">{l.name}</a>{#if l.variant}<div class="label break-words">{l.variant}</div>{/if}
        {#if retail}<div class="mt-1 flex items-center gap-1"><Button variant="outline" size="icon-sm" aria-label={`One less ${l.name}`} onclick={()=>setPieces(i,l.pieces-1)}><Minus/></Button><span class="w-10 text-center tabular-nums">{l.pieces}</span><Button variant="outline" size="icon-sm" aria-label={`One more ${l.name}`} onclick={()=>setPieces(i,l.pieces+1)}><Plus/></Button><span class="label ml-2 tabular-nums">× {money(l.pricePaise??0)}</span></div>
        {:else}<div class="label">{grams(l.weightMg)}{l.touchBps?` · ${percent(l.touchBps)}`:''}{l.pieces?` · ${l.pieces} pcs`:''}{l.pricePaise?` · about ${money(l.pricePaise*l.pieces)}`:''}</div>{/if}{#if l.note}<div class="label break-words">{l.note}</div>{/if}</div>
        <div class="flex shrink-0 items-start gap-1">{#if retail}<span class="pt-2 font-medium tabular-nums">{money((l.pricePaise??0)*l.pieces)}</span>{/if}<Button variant="ghost" size="icon" aria-label={`Remove ${l.name}`} onclick={()=>remove(i)}><Trash2/></Button></div></div>
      {:else}<div class="grid justify-items-center gap-2 py-8 text-center"><ShoppingBag class="text-muted-foreground size-8"/><p class="label">Nothing here yet. Open a product to add it.</p><Button variant="outline" size="sm" href={home}>Browse products</Button></div>{/each}
      {#if count&&retail}<div class="sum-row border-t pt-2 text-lg font-semibold"><span>Total</span><span class="tabular-nums">{money(totalPaise)}</span></div>
      {:else if count}<div class="sum-row border-t pt-2 font-semibold"><span>Total weight</span><span>{grams(totalMg)}</span></div>{#if totalPaise}<div class="sum-row label"><span>Priced variants, about</span><span class="tabular-nums">{money(totalPaise)}</span></div>{/if}{/if}
     </section>
     <section class="grid gap-4 rounded-lg border p-4" aria-label="Your details">
      {#if visitor}
       <div class="flex items-start justify-between gap-3 rounded-md bg-muted px-3 py-2"><p class="flex items-start gap-2">{#if visitor.way==='customer'||visitor.match==='annex'}<BadgeCheck class="mt-0.5 size-4 shrink-0"/>{/if}<span>{matchWords(visitor)}</span></p><Button variant="ghost" size="sm" disabled={busy} onclick={signOut}>Sign out</Button></div>
      {:else}
       <div class="flex flex-wrap gap-1.5" role="radiogroup" aria-label="How to order">{#each [['new','New customer'],['customer','I have a customer ID'],['annex','I use AnnexOne']] as [value,label] (value)}<label class="choice"><input type="radio" class="sr-only" name="way" {value} bind:group={way}/>{label}</label>{/each}</div>
       {#if way!=='new'}<form class="grid gap-3" onsubmit={signIn}>
        <p class="label">{way==='customer'?`Use the user ID and password ${page.seller.name} gave you.`:'Your AnnexOne account signs you in here only. It opens nothing else, and the business never sees your password.'}</p>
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
        <div class="field"><span class="label">State</span><StatePicker bind:value={buyer.state}/></div>
        <label class="field sm:col-span-2"><span class="label">GSTIN (optional)</span><Input bind:value={buyer.gstin} maxlength={15} oninput={upper}/></label>
        <label class="field sm:col-span-2"><span class="label">Note for the business (optional)</span><Textarea bind:value={note} rows={2} maxlength={1000}/></label>
       </div>
       {#if retail}
        {#if payWays.length>1}<div class="grid gap-2 sm:grid-cols-2" role="radiogroup" aria-label="How to pay">
         <label class={['flex cursor-pointer items-start gap-2.5 rounded-lg border p-3',payWay==='online'&&'border-black ring-1 ring-black']}><input type="radio" class="mt-1" name="pay" value="online" bind:group={payWay}/><span><span class="font-medium">Pay online now</span><span class="label block">UPI, cards or net banking on PhonePe</span></span></label>
         <label class={['flex cursor-pointer items-start gap-2.5 rounded-lg border p-3',payWay==='later'&&'border-black ring-1 ring-black']}><input type="radio" class="mt-1" name="pay" value="later" bind:group={payWay}/><span><span class="font-medium">Pay later</span><span class="label block">{page.seller.name} confirms, then you pay them</span></span></label>
        </div>{:else if !payWays.length}<p class="text-destructive">Online payment is not available right now. Contact {page.seller.name} to order.</p>{/if}
       {/if}
       {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
       <Button type="submit" size="lg" disabled={busy||!count||(retail&&!payWays.length)}>{#if retail&&payWay==='online'&&payWays.includes('online')}<Wallet data-icon="inline-start"/>{busy?'Opening PhonePe…':`Pay ${money(totalPaise)}`}{:else}{busy?'Placing…':'Place order'}{/if}</Button>
       <p class="label">Your details go only to {page.seller.name}, to handle this order.{retail&&payWay==='online'?' Payments are taken by PhonePe through AnnexOne for '+page.seller.name+'.':''}</p>
      </form>{/if}
     </section>
    </div>
   </div>
  {/if}

 {:else if sub==='orders'}
  <div class="mx-auto grid w-full max-w-xl gap-4">
   <div><h1 class="text-xl font-semibold">My orders</h1><p class="label">Orders placed from this browser{visitor?', and yours as '+visitor.name:''}. Each opens its tracking page.</p></div>
   <ul class="grid gap-2">{#each mine??orders.map((o):MyOrder=>({code:o.code,track:o.track,status:'',items:0,pieces:0,linkName:'',createdAt:''})) as o (o.track)}<li><a href={`/t/${o.track}`} class="flex items-center justify-between gap-3 rounded-lg border px-4 py-3 hover:bg-muted">
    <span class="grid min-w-0 gap-0.5"><span class="flex items-center gap-2 font-medium"><ClipboardList class="size-4 shrink-0"/>{o.code}</span>{#if o.createdAt}<span class="label text-xs">{[dateLabel(o.createdAt),o.kind==='retail'?`${o.pieces} piece${o.pieces===1?'':'s'}`:`${o.items} item${o.items===1?'':'s'}`,o.linkName].filter(Boolean).join(' · ')}</span>{/if}</span>
    <span class="flex shrink-0 flex-col items-end gap-1">{#if o.status}<Status value={o.status}/>{:else}<span class="label">Track</span>{/if}{#if o.totalPaise}<span class="text-sm font-medium tabular-nums">{money(o.totalPaise)}</span>{/if}{#if o.pay}<span class="label text-xs">{payWords[o.pay]??o.pay}</span>{/if}</span></a></li>
   {:else}<li class="grid justify-items-center gap-2 rounded-lg border py-10 text-center"><ClipboardList class="text-muted-foreground size-8"/><p class="label">No orders from this browser yet.</p><Button variant="outline" size="sm" href={home}>Browse products</Button></li>{/each}</ul>
  </div>

 {:else if sub==='about'}
  <div class="grid gap-10">
   <section class="grid gap-6 md:grid-cols-[minmax(0,2fr)_minmax(0,1fr)] md:gap-10">
    <div class="grid content-start gap-3"><p class="label font-medium tracking-wide uppercase">About us</p><h1 class="text-2xl font-semibold tracking-tight md:text-3xl">{page.seller.name}</h1>
     <p class="text-muted-foreground text-base leading-relaxed whitespace-pre-wrap">{page.about||page.bannerText||`${page.seller.name} is a ${(page.seller.businessType||'jewellery business').toLowerCase()}${place?` in ${place}`:''}.`}</p></div>
    <dl class="grid content-start gap-3 rounded-lg border p-4">
     {#if page.seller.businessType}<div><dt class="label">Business</dt><dd class="font-medium">{page.seller.businessType}</dd></div>{/if}
     {#if place}<div><dt class="label">Based in</dt><dd class="font-medium">{place}</dd></div>{/if}
     {#if page.metal}<div><dt class="label">On this page</dt><dd class="font-medium">{products.length} {page.metal.toLowerCase()} product{products.length===1?'':'s'}</dd></div>{/if}
     {#if page.seller.gstin}<div><dt class="label">GSTIN</dt><dd class="font-medium">{page.seller.gstin}</dd></div>{/if}
    </dl>
   </section>
   {#if groupFacet.length}<section class="grid gap-3"><h2 class="text-lg font-semibold">Our collections</h2>
    <ul class="grid grid-cols-2 gap-3 md:grid-cols-4">{#each groupFacet as [g,n] (g)}{@const cover=products.find(p=>p.group===g&&p.images?.length)}<li><button type="button" class="group grid w-full overflow-hidden rounded-lg border text-left hover:shadow-md" onclick={()=>browse(g)}>
     <span class="grid aspect-[4/3] place-items-center overflow-hidden bg-muted">{#if cover?.images}<img src={image(cover.images[0],true)} alt="" loading="lazy" class="size-full object-cover transition-transform duration-300 group-hover:scale-105"/>{:else}<Gem class="text-muted-foreground size-7"/>{/if}</span>
     <span class="grid p-3"><span class="font-medium">{g}</span><span class="label">{n} product{n===1?'':'s'}</span></span>
    </button></li>{/each}</ul>
   </section>{/if}
   <section class="flex flex-wrap items-center justify-between gap-4 rounded-lg bg-black px-6 py-8 text-white">
    <div><h2 class="text-lg font-semibold">Like something you see?</h2><p class="text-sm text-white/70">Add it to your order and {page.seller.name} confirms the price with you.</p></div>
    <div class="flex flex-wrap gap-2"><Button variant="secondary" href={home}>Browse products</Button><Button variant="outline" class="border-white/40 bg-transparent text-white hover:bg-white/10 hover:text-white" href={`${base}/contact`}>Contact us</Button></div>
   </section>
  </div>

 {:else if sub==='contact'}
  <div class="grid gap-8 md:grid-cols-[minmax(0,1fr)_minmax(0,1.2fr)] md:gap-10">
   <section class="grid content-start gap-4">
    <div><p class="label font-medium tracking-wide uppercase">Contact us</p><h1 class="text-2xl font-semibold tracking-tight md:text-3xl">We are happy to help</h1><p class="text-muted-foreground mt-1">Call, write, or send a message here about a product, an order or your account.</p></div>
    <ul class="grid gap-2">
     {#if page.seller.phone}<li class="flex items-center gap-3 rounded-lg border p-3"><span class="grid size-9 shrink-0 place-items-center rounded-md bg-muted"><Phone class="size-4"/></span><span class="min-w-0 flex-1"><span class="label block">Phone</span><a href={`tel:${page.seller.phone}`} class="font-medium hover:underline">{page.seller.phone}</a></span><a href={whatsapp(page.seller.phone)} target="_blank" rel="noopener noreferrer" class="label inline-flex items-center gap-1 hover:text-black"><MessageCircle class="size-3.5"/>WhatsApp</a></li>{/if}
     {#if page.seller.email}<li class="flex items-center gap-3 rounded-lg border p-3"><span class="grid size-9 shrink-0 place-items-center rounded-md bg-muted"><Mail class="size-4"/></span><span class="min-w-0"><span class="label block">Email</span><a href={`mailto:${page.seller.email}`} class="font-medium break-all hover:underline">{page.seller.email}</a></span></li>{/if}
     {#if address||place}<li class="flex items-center gap-3 rounded-lg border p-3"><span class="grid size-9 shrink-0 place-items-center rounded-md bg-muted"><MapPin class="size-4"/></span><span class="min-w-0 flex-1"><span class="label block">{address?'Address':'Based in'}</span><span class="font-medium">{address||place}</span></span>{#if address}<a href={`https://www.google.com/maps/search/?api=1&query=${encodeURIComponent(`${page.seller.name}, ${address}`)}`} target="_blank" rel="noopener noreferrer" class="label inline-flex shrink-0 items-center gap-1 hover:text-black"><ExternalLink class="size-3.5"/>Map</a>{/if}</li>{/if}
     <li class="flex items-center gap-3 rounded-lg border p-3"><span class="grid size-9 shrink-0 place-items-center rounded-md bg-muted"><LifeBuoy class="size-4"/></span><span class="min-w-0"><span class="label block">Something wrong, or a suspicious message?</span><a href={`/help?link=${token}`} class="font-medium hover:underline">Customer care</a></span></li>
    </ul>
   </section>
   <section class="rounded-lg border p-4 md:p-6">
    {#if sent}<div class="grid justify-items-center gap-3 py-8 text-center"><CircleCheck class="size-10"/><h2 class="text-lg font-semibold">Message sent</h2><p class="text-muted-foreground">{page.seller.name} replies by phone or email, and on your message's own page.</p><Button href={`/help/${sent}`}>Open my message</Button><p class="label">Keep that page's address to read replies. It is private to you.</p></div>
    {:else}<form class="grid gap-3" onsubmit={contact}>
     <h2 class="font-semibold">Send us a message</h2>
     <label class="field"><span class="label">About</span><select class="select" bind:value={message.topic}>{#each contactTopics as [value,label] (value)}<option {value}>{label}</option>{/each}</select></label>
     <div class="grid-form">
      <label class="field sm:col-span-2"><span class="label">Your name</span><Input bind:value={message.name} required minlength={2} maxlength={100} oninput={title} autocomplete="name"/></label>
      <label class="field"><span class="label">Phone</span><Input bind:value={message.phone} type="tel" pattern={patterns.phone} autocomplete="tel"/></label>
      <label class="field"><span class="label">Email</span><Input bind:value={message.email} type="email" maxlength={254} autocomplete="email"/></label>
     </div>
     <label class="field"><span class="label">Message</span><Textarea bind:value={message.text} rows={5} required minlength={10} maxlength={2000}/></label>
     <p class="label">Give a phone number or an email so we can reply. Do not type passwords or card numbers here.</p>
     {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
     <Button type="submit" disabled={busy}><Send data-icon="inline-start"/>{busy?'Sending…':'Send message'}</Button>
    </form>{/if}
   </section>
  </div>

 {:else}<div class="grid justify-items-center gap-3 py-16 text-center"><p>This page does not exist.</p>{@render back('Go to the shop')}</div>{/if}
</Frame>
{/if}
