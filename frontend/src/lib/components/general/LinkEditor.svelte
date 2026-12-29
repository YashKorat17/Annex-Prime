<script module lang="ts">
 // Changes nobody saved yet stay with this tab, by company and link: leaving the page, or a reload, loses nothing.
 const keyOf=(company:string,id:string)=>`annex:link:${company}:${id}`;
 const read=(key:string)=>{try{return sessionStorage.getItem(key)??''}catch{return ''}};
 const write=(key:string,text:string)=>{try{if(text)sessionStorage.setItem(key,text);else sessionStorage.removeItem(key)}catch{/* no storage: only this page knows them */}};
 /** Whether a link has changes made here that were not saved. */
 export const unsaved=(company:string,id:string)=>!!read(keyOf(company,id));
</script>
<script lang="ts">
 import { onDestroy, tick, untrack } from 'svelte';
 import { ArrowDown, ArrowLeft, ArrowUp, BookImage, Check, Copy, ExternalLink, ImagePlus, Images, LayoutGrid, LayoutList, Plus, Search, Table2, Trash2, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import * as InputGroup from '$lib/components/ui/input-group';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import { Switch } from '$lib/components/ui/switch';
 import * as Tabs from '$lib/components/ui/tabs';
 import { Textarea } from '$lib/components/ui/textarea';
 import { linkAccents, type PrintAccent } from '$lib/accents';
 import { api, type Reply } from '$lib/api';
 import type { BrochureLook, BrochureStyle } from '$lib/brochure';
 import { brochureUrl, type BrochureLink, type BrochurePick, type LinkAuto, type LinkRow } from '$lib/brochurepicks';
 import { noContact, type LinkSite } from '$lib/linkpage';
 import { goBack } from '$lib/router.svelte';
 import { imageSrc, type ERPRecord } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // One link (/links?link=<id>, or new): which products stand on it, its banners, its own pages such as About us, how to reach the
 // business, and how it looks. What is changed here goes out when it is saved, all at once, so visitors never see it half done.
 // Words and photos changed for one product alone, and range groups, are the PDF Maker's: a link made there keeps them.
 let {store,id,onsaved}:{store:WorkspaceStore;id:string;onsaved:(l:LinkRow,fresh:boolean)=>void}=$props();
 interface Draft{name:string;picks:BrochurePick[];auto:LinkAuto;look:BrochureLook;show:string[];by:string;site:LinkSite}
 const key=untrack(()=>keyOf(store.company.id,id)),fresh=untrack(()=>id==='new');
 const blank=():Draft=>({name:'',picks:[],auto:{on:true,metals:[],categories:[],photo:false,stock:false},
  look:{style:'cards',photos:0,title:store.company.name.slice(0,80),subtitle:'',paper:'A4',wide:false,per:6,accent:'',cover:true,fill:true,contact:true},
  show:['code','category','touch','ranges','weight','size','stones'],by:'category',site:{notice:'',banners:[],pages:[],contact:noContact()}});
 const draftOf=(l:BrochureLink):Draft=>{const b=blank();return{name:l.name??'',picks:l.picks??[],auto:{...b.auto,on:false,...l.auto},look:{...b.look,...l.look},show:l.show??[],by:l.by??'',
  site:{notice:l.site?.notice??'',banners:l.site?.banners??[],pages:l.site?.pages??[],contact:{...noContact(),...l.site?.contact}}}};
 let link=$state.raw<{token:string;off:boolean}|null>(null);
 let d=$state<Draft|null>(null);let failed=$state('');let saving=$state(false);
 // What the server holds, as last read or saved: whatever differs from it is not saved yet.
 let held=$state('');
 let now=$derived(d?JSON.stringify(d):'');let dirty=$derived(!!d&&now!==held);
 async function load(){
  failed='';
  try{
   const l=fresh?null:(await api<Reply<BrochureLink>>(`/brochures/${id}`)).data;
   const next=l?draftOf(l):blank(),mine=read(key);
   held=JSON.stringify(next);link=l?{token:l.token,off:l.off}:null;d=next;
   if(mine&&mine!==held){try{d=JSON.parse(mine) as Draft;toast.info('Your changes that were not saved are back',{action:{label:'Discard',onClick:()=>{d=JSON.parse(held) as Draft}}})}catch{/* written by an older version */}}
  }catch(e){failed=(e as Error).message}
 }
 untrack(()=>void load());
 $effect(()=>{const text=dirty?now:'',t=setTimeout(()=>{if(d)write(key,text)},400);return()=>clearTimeout(t)});
 onDestroy(()=>{if(d)write(key,dirty?now:'')});
 async function save(){
  if(!d||saving)return;saving=true;const sent=now;
  try{
   const r=await api<Reply<LinkRow>>(fresh?'/brochures':`/brochures/${id}`,fresh?'POST':'PATCH',JSON.parse(sent));
   held=sent;write(key,'');link={token:r.data.token,off:r.data.off};
   if(fresh){let copied=false;try{await navigator.clipboard.writeText(brochureUrl(r.data.token));copied=true}catch{/* it can be copied from the list */}toast.success(copied?'The link is ready and copied':r.message)}
   else toast.success(r.message,{action:{label:'Open',onClick:()=>window.open(brochureUrl(r.data.token),'_blank','noopener')}});
   onsaved(r.data,fresh);
  }catch(e){toast.error((e as Error).message)}finally{saving=false}
 }
 async function copy(){if(!link)return;try{await navigator.clipboard.writeText(brochureUrl(link.token));toast.success('Link copied')}catch{toast.info(brochureUrl(link.token))}}

 // ---------- products ----------
 let products=$derived(store.records.filter(r=>r.kind==='products').sort((a,b)=>a.name.localeCompare(b.name)));
 let byId=$derived(new Map(products.map(p=>[p.id,p])));
 let metals=$derived(store.settings.metals.map(m=>m.name));
 const categoryOf=(p:ERPRecord)=>(p.category??'').trim();
 const inMetals=(p:ERPRecord)=>!d?.auto.metals.length||d.auto.metals.includes(p.metal);
 let categories=$derived.by(()=>{const m=new Map<string,number>();for(const p of products)if(inMetals(p))m.set(categoryOf(p),(m.get(categoryOf(p))??0)+1);
  // One that was chosen before and has no product now stays on the list, so it can be unticked.
  for(const c of d?.auto.categories??[])if(!m.has(c))m.set(c,0);
  return [...m].sort((a,b)=>Number(!a[0])-Number(!b[0])||a[0].localeCompare(b[0]))});
 const inStock=(p:ERPRecord)=>(p.stocks??[]).some(s=>!s.unfinished&&(s.weightMg>0||(s.pieces??0)>0));
 let itself=$derived(d?.auto.on?products.filter(p=>inMetals(p)&&(!d!.auto.categories.length||d!.auto.categories.includes(categoryOf(p)))&&(!d!.auto.photo||!!p.images?.length)&&(!d!.auto.stock||inStock(p))):[]);
 let chosen=$derived(new Set(d?.picks.map(p=>p.id)));let designs=$derived(d?.picks.filter(p=>p.kind==='design').length??0);
 let shown=$derived(new Set([...itself.map(p=>p.id),...(d?.picks??[]).filter(p=>p.kind==='design'||byId.has(p.id)).map(p=>p.id)]).size);
 const flip=(list:string[],v:string,on:boolean)=>on?[...new Set([...list,v])]:list.filter(x=>x!==v);
 let q=$state('');let limit=$state(20);let onlyChosen=$state(false);
 let found=$derived.by(()=>{const s=q.trim().toLowerCase(),of=onlyChosen?products.filter(p=>chosen.has(p.id)):products;return s?of.filter(p=>`${p.name} ${p.code} ${p.category??''}`.toLowerCase().includes(s)):of});
 $effect(()=>{void q;void onlyChosen;limit=20});
 function choose(list:ERPRecord[]){if(!d)return;const next=[...d.picks];for(const p of list)if(!chosen.has(p.id)&&next.length<500)next.push({kind:'product',id:p.id,groups:['']});if(next.length===500)toast.info('A link holds up to 500 chosen one by one');d.picks=next}
 const drop=(p:string)=>{if(d)d.picks=d.picks.filter(x=>x.id!==p)};

 // ---------- banners and pages ----------
 // The picture being put up, by the place it goes to.
 let sending=$state('');
 async function picture(e:Event,at:string,put:(image:string)=>void){
  const input=e.currentTarget as HTMLInputElement,file=input.files?.[0];input.value='';if(!file)return;
  sending=at;try{put(await store.addImage(file,'links'))}catch(x){toast.error((x as Error).message)}finally{sending=''}
 }
 const swap=<T,>(list:T[],i:number,by:number)=>{const next=[...list];[next[i],next[i+by]]=[next[i+by],next[i]];return next};
 function addBanner(){d?.site.banners.push({image:'',title:'',text:'',button:'',to:'products'})}
 function addPage(title=''){d?.site.pages.push({id:crypto.randomUUID(),title,text:'',image:''});const n=d?.site.pages.length??0;void tick().then(()=>document.getElementById(`link-page-${n-1}`)?.focus())}
 // A banner whose page was deleted leads to the products again.
 function dropPage(i:number){if(!d)return;const gone=`page:${d.site.pages[i].id}`;d.site.pages.splice(i,1);for(const b of d.site.banners)if(b.to===gone)b.to='products'}
 let headings=$derived(d?.by==='category'?[...new Set([...itself,...products.filter(p=>chosen.has(p.id))].map(categoryOf).filter(Boolean))].sort((a,b)=>a.localeCompare(b)):[]);

 // ---------- how it looks ----------
 const styles:[BrochureStyle,string,string,typeof BookImage][]=[['cards','Cards','Photo above the details',LayoutGrid],['list','List','Photo beside the details',LayoutList],['photos','Gallery','Photos with the name and code',Images],['table','Price list','A line each, a column a detail',Table2]];
 const lines=[['code','Code'],['category','Category'],['touch','Touch'],['ranges','Weight and size ranges'],['stock','Weight in stock'],['rate','Sale rate'],['wastage','Sale wastage'],['hsn','HSN'],['weight','Design weight'],['size','Design size'],['stones','Diamonds and stones'],['notes','Notes']] as const;
 const colours=Object.entries(linkAccents).filter(([k])=>k!=='blue') as [PrintAccent,(typeof linkAccents)['']][];
 let tab=$state('products');
 const account=$derived([store.company.phone,store.company.email,[store.company.city,store.company.state].filter(Boolean).join(', ')].filter(Boolean));
</script>

{#snippet head(title:string,about:string)}<div class="grid gap-0.5"><h3 class="font-semibold">{title}</h3><p class="label text-sm">{about}</p></div>{/snippet}

{#snippet image(at:string,value:string,css:string,put:(image:string)=>void)}
 <div class="grid content-start gap-2"><label class={['group relative grid cursor-pointer place-items-center overflow-hidden rounded-2xl border border-dashed bg-muted/50 text-center transition-colors hover:bg-muted has-focus-visible:ring-3 has-focus-visible:ring-ring/50',css]}>
   {#if value}<img src={imageSrc(value,true)} alt="" class="absolute inset-0 size-full object-cover"/>{:else}<span class="label grid justify-items-center gap-1 p-3 text-sm"><ImagePlus class="size-5"/>{sending===at?'Uploading…':'Add a picture'}</span>{/if}
   <input type="file" accept="image/*" class="sr-only" aria-label={value?'Change the picture':'Add a picture'} disabled={!!sending} onchange={e=>void picture(e,at,put)}/></label>
  {#if value}<div class="flex items-center gap-1"><span class="label text-xs">{sending===at?'Uploading…':'Press the picture to change it'}</span><Button size="sm" variant="ghost" class="ml-auto" onclick={()=>put('')}>Remove</Button></div>{/if}</div>
{/snippet}

{#snippet order(i:number,n:number,what:string,move:(by:number)=>void,remove:()=>void)}
 <div class="flex shrink-0"><Button variant="ghost" size="icon-sm" disabled={!i} aria-label={`Move ${what} up`} onclick={()=>move(-1)}><ArrowUp/></Button><Button variant="ghost" size="icon-sm" disabled={i===n-1} aria-label={`Move ${what} down`} onclick={()=>move(1)}><ArrowDown/></Button><Button variant="ghost" size="icon-sm" aria-label={`Delete ${what}`} onclick={remove}><Trash2/></Button></div>
{/snippet}

<div class="mx-auto grid max-w-4xl gap-4">
 <div class="save-bar max-sm:justify-start"><Button variant="ghost" size="sm" class="mr-auto -ml-2" onclick={()=>goBack('/links')}><ArrowLeft data-icon="inline-start"/>Links</Button>
  {#if link}<Button variant="outline" onclick={()=>void copy()}><Copy data-icon="inline-start"/>Copy</Button><Button variant="outline" href={brochureUrl(link.token)} target="_blank" rel="noopener"><ExternalLink data-icon="inline-start"/>Open</Button>{/if}
  <Button disabled={!d||saving||!!sending||(!dirty&&!fresh)} onclick={()=>void save()}>{saving?'Saving…':fresh?'Make the link':dirty?'Save':'Saved'}</Button></div>
 {#if failed}<div class="grid justify-items-center gap-2 rounded-2xl border border-dashed px-3 py-10 text-center"><p>{failed}</p><Button size="sm" variant="outline" onclick={()=>void load()}>Try again</Button></div>
 {:else if !d}<Skeleton class="h-10 w-full"/><Skeleton class="h-72 w-full"/>
 {:else}
  <div class="flex flex-wrap items-end gap-3"><label class="grid min-w-52 flex-1 gap-1.5"><span class="label">Name of this link (only you see it)</span><Input bind:value={d.name} maxlength={60} placeholder="Such as Wedding, or Shop window"/></label>{#if link?.off}<Badge variant="secondary" class="mb-2">Closed</Badge>{/if}</div>
  <Tabs.Root bind:value={tab} class="gap-4"><Tabs.List class="no-scrollbar w-full justify-start overflow-x-auto"><Tabs.Trigger value="products">Products</Tabs.Trigger><Tabs.Trigger value="banners">Banners{d.site.banners.length?` (${d.site.banners.length})`:''}</Tabs.Trigger><Tabs.Trigger value="pages">Pages{d.site.pages.length?` (${d.site.pages.length})`:''}</Tabs.Trigger><Tabs.Trigger value="contact">Contact</Tabs.Trigger><Tabs.Trigger value="look">Appearance</Tabs.Trigger></Tabs.List>

  <Tabs.Content value="products" class="grid gap-4">
   <p class="label text-sm" role="status">{shown===1?'1 is on this link now.':`${shown} are on this link now.`}</p>
   <section class="grid gap-4 rounded-2xl border bg-white p-4">
    <label class="flex items-start justify-between gap-4">{@render head('Products come by themselves','Products you add later show on the link too, without any change here.')}<Switch bind:checked={d.auto.on}/></label>
    {#if d.auto.on}
     {#if metals.length>1}<fieldset class="grid gap-2"><legend class="label mb-2">Metals (none ticked: all)</legend><div class="flex flex-wrap gap-x-5 gap-y-2">{#each metals as m (m)}<label class="flex items-center gap-2 text-sm"><Checkbox checked={d.auto.metals.includes(m)} onCheckedChange={v=>{if(d)d.auto.metals=flip(d.auto.metals,m,!!v)}}/>{m}</label>{/each}</div></fieldset>{/if}
     <fieldset class="grid gap-2"><legend class="label mb-2">Categories (none ticked: all)</legend><div class="grid max-h-72 gap-0.5 overflow-y-auto rounded-md border p-1.5 sm:grid-cols-2">{#each categories as [name,n] (name)}<label class="flex items-center gap-2.5 rounded px-2 py-1.5 text-sm hover:bg-muted"><Checkbox checked={d.auto.categories.includes(name)} onCheckedChange={v=>{if(d)d.auto.categories=flip(d.auto.categories,name,!!v)}}/>{#if name}<span class="min-w-0 flex-1 truncate" translate="no">{name}</span>{:else}<span class="min-w-0 flex-1">No category</span>{/if}<span class="label text-xs tabular-nums">{n}</span></label>{:else}<p class="label px-2 py-6 text-center sm:col-span-2">No products yet</p>{/each}</div></fieldset>
     <div class="flex flex-wrap gap-x-6 gap-y-2 text-sm"><label class="flex items-center gap-2"><Switch size="sm" bind:checked={d.auto.photo}/>With a photo only</label><label class="flex items-center gap-2"><Switch size="sm" bind:checked={d.auto.stock}/>In stock only</label></div>
    {/if}
   </section>
   <section class="grid gap-3 rounded-2xl border bg-white p-4">
    {@render head('Chosen one by one',d.auto.on?'These stand first, before the ones that come by themselves.':'Only these show on the link.')}
    <InputGroup.Root><InputGroup.Addon><Search/></InputGroup.Addon><InputGroup.Input type="search" placeholder="Search name, code or category" aria-label="Search products" bind:value={q}/></InputGroup.Root>
    <div class="flex flex-wrap items-center gap-2 text-sm"><span class="label">{d.picks.length-designs===1?'1 chosen':`${d.picks.length-designs} chosen`}</span>{#if designs}<span class="label">· {designs===1?'1 CAD design':`${designs} CAD designs`} from the PDF Maker</span>{/if}
     <label class="ml-auto flex items-center gap-2"><Switch size="sm" bind:checked={onlyChosen}/>Chosen only</label>{#if q.trim()&&found.some(p=>!chosen.has(p.id))}<Button size="sm" variant="outline" onclick={()=>choose(found)}>Add all {found.length} found</Button>{/if}{#if d.picks.length}<Button size="sm" variant="ghost" onclick={()=>{if(!d)return;const was=d.picks;d.picks=[];toast.info('Nothing is chosen now',{action:{label:'Undo',onClick:()=>{if(d)d.picks=was}}})}}>Clear</Button>{/if}</div>
    <ul class="grid max-h-[28rem] gap-0.5 overflow-y-auto rounded-md border p-1.5">{#each found.slice(0,limit) as p (p.id)}<li class="flex min-w-0 items-center gap-2.5 rounded px-1.5 py-1">{#if p.images?.[0]}<img src={imageSrc(p.images[0],true)} alt="" loading="lazy" decoding="async" class="size-11 shrink-0 rounded-md border bg-white object-cover"/>{:else}<span class="grid size-11 shrink-0 place-items-center rounded-md border bg-muted text-muted-foreground"><BookImage class="size-4"/></span>{/if}<span class="min-w-0 flex-1" translate="no"><span class="block truncate text-sm font-medium">{p.name}</span><span class="label block truncate text-xs">{[p.code,p.category].filter(Boolean).join(' · ')}</span></span>
      {#if chosen.has(p.id)}<Button size="sm" variant="ghost" aria-label={`Take ${p.name} out`} onclick={()=>drop(p.id)}><Check data-icon="inline-start"/>Added</Button>{:else}<Button size="sm" variant="outline" aria-label={`Add ${p.name}`} onclick={()=>choose([p])}><Plus data-icon="inline-start"/>Add</Button>{/if}</li>{:else}<li class="label px-2 py-6 text-center">{products.length?'No product matches':'No products yet'}</li>{/each}
     {#if found.length>limit}<li class="grid"><Button variant="ghost" size="sm" onclick={()=>limit+=60}>Show more ({found.length-limit})</Button></li>{/if}</ul>
   </section>
  </Tabs.Content>

  <Tabs.Content value="banners" class="grid gap-4">
   <p class="label text-sm">Wide pictures at the top of the page, one after another. Words over a picture are optional.</p>
   {#each d.site.banners as b,i (b)}<section class="grid gap-4 rounded-2xl border bg-white p-4">
    <div class="flex items-center justify-between gap-2"><h3 class="font-semibold">Banner {i+1}</h3>{@render order(i,d.site.banners.length,`banner ${i+1}`,by=>{if(d)d.site.banners=swap(d.site.banners,i,by)},()=>d?.site.banners.splice(i,1))}</div>
    <div class="grid gap-4 sm:grid-cols-[minmax(0,1fr)_minmax(0,1.2fr)]">{@render image(`b${i}`,b.image,'aspect-video',v=>b.image=v)}
     <div class="grid content-start gap-3"><label class="grid gap-1.5"><span class="label">Heading</span><Input bind:value={b.title} maxlength={90}/></label><label class="grid gap-1.5"><span class="label">Line under it</span><Input bind:value={b.text} maxlength={240}/></label>
      <div class="grid grid-cols-2 gap-3"><label class="grid gap-1.5"><span class="label">Button</span><Input bind:value={b.button} maxlength={30} placeholder="Such as See the rings"/></label><label class="grid gap-1.5"><span class="label">It opens</span><NativeSelect class="w-full" bind:value={b.to}><option value="products">All products</option>{#each d.site.pages.filter(p=>p.title) as p (p.id)}<option value={`page:${p.id}`}>{p.title}</option>{/each}{#each headings as h (h)}<option value={`in:${h}`}>{h}</option>{/each}{#if b.to.startsWith('in:')&&!headings.includes(b.to.slice(3))}<option value={b.to}>{b.to.slice(3)}</option>{/if}</NativeSelect></label></div></div></div>
   </section>{/each}
   {#if d.site.banners.length<8}<Button variant="outline" class="justify-self-start" onclick={addBanner}><Plus data-icon="inline-start"/>Add a banner</Button>{/if}
  </Tabs.Content>

  <Tabs.Content value="pages" class="grid gap-4">
   <p class="label text-sm">Pages of your own, in the menu beside the designs: who you are, how you make things, exchange and returns.</p>
   {#each d.site.pages as p,i (p.id)}<section class="grid gap-4 rounded-2xl border bg-white p-4">
    <div class="flex items-end justify-between gap-3"><label class="grid min-w-0 flex-1 gap-1.5"><span class="label">Name in the menu</span><Input id={`link-page-${i}`} bind:value={p.title} maxlength={40} placeholder="About us"/></label>{@render order(i,d.site.pages.length,`page ${i+1}`,by=>{if(d)d.site.pages=swap(d.site.pages,i,by)},()=>dropPage(i))}</div>
    <div class="grid gap-4 sm:grid-cols-[minmax(0,1fr)_minmax(0,1.6fr)]">{@render image(`p${i}`,p.image,'aspect-4/3',v=>p.image=v)}<label class="grid content-start gap-1.5"><span class="label">Text (leave an empty line between paragraphs)</span><Textarea bind:value={p.text} maxlength={8000} class="min-h-40"/></label></div>
    {#if !p.text.trim()&&!p.image}<p class="text-sm text-amber-700">Write something or add a picture: an empty page is left out.</p>{/if}
   </section>{/each}
   {#if d.site.pages.length<8}<div class="flex flex-wrap gap-2">{#if !d.site.pages.length}<Button variant="outline" onclick={()=>addPage('About us')}><Plus data-icon="inline-start"/>Add About us</Button>{/if}<Button variant="outline" onclick={()=>addPage()}><Plus data-icon="inline-start"/>Add a page</Button></div>{/if}
  </Tabs.Content>

  <Tabs.Content value="contact" class="grid gap-4">
   <section class="grid gap-4 rounded-2xl border bg-white p-4">
    <label class="flex items-start justify-between gap-4">{@render head('Show the phone, email and city of your business',account.length?account.join(' · '):'Your business has none yet: add them in Settings.')}<Switch bind:checked={d.look.contact}/></label>
   </section>
   <section class="@container grid gap-4 rounded-2xl border bg-white p-4">
    {@render head('For this link','What you write here stands in place of your business’s own. Leave a field empty to leave it out.')}
    <div class="grid gap-4 @lg:grid-cols-2">
     <label class="grid gap-1.5"><span class="label">WhatsApp number, with its country code</span><Input type="tel" bind:value={d.site.contact.whatsapp} maxlength={24} placeholder="91 98250 12345"/></label>
     <label class="grid gap-1.5"><span class="label">Phone</span><Input type="tel" bind:value={d.site.contact.phone} maxlength={60}/></label>
     <label class="grid gap-1.5"><span class="label">Email</span><Input type="email" bind:value={d.site.contact.email} maxlength={120}/></label>
     <label class="grid gap-1.5"><span class="label">Google Maps address</span><Input type="url" bind:value={d.site.contact.map} maxlength={500} placeholder="https://maps.app.goo.gl/…"/></label>
     <label class="grid gap-1.5"><span class="label">Address</span><Textarea bind:value={d.site.contact.address} maxlength={400}/></label>
     <label class="grid gap-1.5"><span class="label">Opening hours</span><Textarea bind:value={d.site.contact.hours} maxlength={300} placeholder="Monday to Saturday, 10 am to 8 pm"/></label>
     <label class="grid gap-1.5"><span class="label">Instagram</span><Input type="url" bind:value={d.site.contact.instagram} maxlength={500} placeholder="https://instagram.com/…"/></label>
     <label class="grid gap-1.5"><span class="label">Facebook</span><Input type="url" bind:value={d.site.contact.facebook} maxlength={500} placeholder="https://facebook.com/…"/></label>
     <label class="grid gap-1.5"><span class="label">YouTube</span><Input type="url" bind:value={d.site.contact.youtube} maxlength={500} placeholder="https://youtube.com/…"/></label>
    </div>
    <p class="label text-sm">With a WhatsApp number, each design has a button that asks you about it.</p>
   </section>
  </Tabs.Content>

  <Tabs.Content value="look" class="grid gap-4">
   <section class="@container grid gap-4 rounded-2xl border bg-white p-4">
    <div class="grid gap-4 @lg:grid-cols-2">
     <label class="grid gap-1.5"><span class="label">Title</span><Input bind:value={d.look.title} maxlength={80} placeholder="Product brochure"/></label>
     <label class="grid gap-1.5"><span class="label">Line under the title (optional)</span><Input bind:value={d.look.subtitle} maxlength={160}/></label>
     <label class="grid gap-1.5 @lg:col-span-2"><span class="label">Notice above the menu (optional)</span><Input bind:value={d.site.notice} maxlength={160} placeholder="Such as Free making until Diwali"/></label>
    </div>
    <div class="grid grid-cols-2 gap-2 @lg:grid-cols-4" role="radiogroup" aria-label="Style">{#each styles as [v,name,about,Icon] (v)}<button type="button" role="radio" aria-checked={d.look.style===v} onclick={()=>{if(d)d.look.style=v}} class={['grid cursor-pointer content-start gap-1 rounded-md border p-2.5 text-left transition-colors',d.look.style===v?'border-foreground bg-muted':'hover:bg-muted/50']}><Icon class="size-4"/><span class="text-sm font-medium">{name}</span><span class="label text-xs leading-snug">{about}</span></button>{/each}</div>
    <div class="grid gap-4 @lg:grid-cols-2">
     <label class="grid gap-1.5"><span class="label">Categories beside the products</span><NativeSelect class="w-full" bind:value={d.by}><option value="category">By category</option><option value="range">By range group</option><option value="">None</option></NativeSelect></label>
     <div class="grid gap-1.5"><span class="label" id="link-colour">Colour of the buttons</span><div class="flex flex-wrap gap-2" role="radiogroup" aria-labelledby="link-colour">{#each colours as [k,a] (k)}<button type="button" role="radio" aria-checked={(d.look.accent==='blue'?'':d.look.accent)===k} aria-label={a.label} title={a.label} class="grid size-9 cursor-pointer place-items-center rounded-full text-white ring-offset-2 ring-offset-white aria-checked:ring-2 aria-checked:ring-foreground" style:background={`rgb(${a.rgb.join(' ')})`} onclick={()=>{if(d)d.look.accent=k}}>{#if (d.look.accent==='blue'?'':d.look.accent)===k}<Check class="size-4"/>{/if}</button>{/each}</div></div>
    </div>
    <div class="flex flex-wrap gap-x-6 gap-y-2.5 text-sm"><label class="flex items-center gap-2"><Switch size="sm" bind:checked={d.look.cover}/>Large title</label><label class="flex items-center gap-2"><Switch size="sm" bind:checked={d.look.fill}/>Photos fill their frame</label></div>
    <fieldset class="grid gap-2"><legend class="label mb-2">Details of each product</legend><div class="grid grid-cols-2 gap-2 text-sm @lg:grid-cols-3">{#each lines as [k,label] (k)}<label class="flex items-center gap-2"><Checkbox checked={d.show.includes(k)} onCheckedChange={v=>{if(d)d.show=flip(d.show,k,!!v)}}/>{label}</label>{/each}</div></fieldset>
    <p class="label text-sm">Only what is ticked leaves AnnexOne. Rates, wastage and stock stay with you unless you tick them.</p>
   </section>
  </Tabs.Content>
  </Tabs.Root>
 {/if}
</div>
