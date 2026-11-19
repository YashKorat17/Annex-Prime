<script lang="ts">
 import { untrack } from 'svelte';
 import { Building2, ChevronDown, ChevronLeft, ChevronRight, ChevronUp, Database, LoaderCircle, Search } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { rootAccounts, rootCompanyData, rootCompanyRows, rootLocked, type RootCompanyData } from '$lib/root';
 import { dateLabel, kindLabels, money, type Kind } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // All data: every company on the server and what it keeps, read only. Pick a company (search by its name, owner, company ID or GSTIN),
 // then a kind: its customers, products, invoices and every other kind of record, its AnnexOne Shop listings and orders, and its activity
 // log: every person's entries in it. A row opens
 // to show everything it holds. Nothing here changes data (backend rootdata.go).
 let {store}:{store:WorkspaceStore}=$props();
 type Row=Record<string,any>;
 type Pick={id:string;name:string;slug:string;city:string;gstin:string;owner:string;email:string};
 const kinds:[string,string][]=[...(['customers','products','invoices','retail','estimates','orders','payments','expenses','racks','commodities','employees','works','wages'] as Kind[]).map(k=>[k,kindLabels[k].many] as [string,string]),['listings','Shop listings'],['shop-orders','Shop orders'],['activity','Activity log']];
 const size=50;
 let q=$state('');let companies=$state<Pick[]>([]);let more=$state(false);let offset=$state(0);let finding=$state(true);
 let chosen=$state<Pick|null>(null);let info=$state<RootCompanyData|null>(null);
 let kind=$state('customers');let find=$state('');let page=$state(1);let rows=$state<Row[]>([]);let total=$state(0);let loading=$state(false);let open=$state<string[]>([]);
 const failed=(e:unknown)=>{if(rootLocked(e))toast.info('The root console locked. Open the Root console tab and confirm your password.');else toast.error((e as Error).message)};
 // Every company of every account, owners first as the root console lists them.
 async function findCompanies(next=false){finding=true;try{const r=await rootAccounts(q.trim(),'',size,next?offset:0);
  const got=r.data.flatMap(x=>(x.companies??[]).map(c=>({id:c.id,name:c.name,slug:c.slug,city:c.city,gstin:c.gstin,owner:x.name,email:x.email})));
  companies=next?[...companies,...got]:got;offset=(next?offset:0)+r.data.length;more=offset<(r.total??0)}catch(e){failed(e)}finally{finding=false}}
 $effect(()=>{void store.changes.root;untrack(()=>void findCompanies())});
 let timer:ReturnType<typeof setTimeout>|undefined;
 function searchCompanies(){clearTimeout(timer);timer=setTimeout(()=>void findCompanies(),300)}
 async function choose(c:Pick){chosen=c;info=null;kind='customers';find='';page=1;try{info=await rootCompanyData(c.id)}catch(e){failed(e)}void load()}
 async function load(){const c=chosen;if(!c)return;loading=true;open=[];try{const r=await rootCompanyRows<Row>(c.id,kind,find.trim(),page,size);if(chosen?.id!==c.id)return;rows=r.data??[];total=r.total??0}catch(e){failed(e);rows=[];total=0}finally{loading=false}}
 function pickKind(k:string){kind=k;find='';page=1;void load()}
 let findTimer:ReturnType<typeof setTimeout>|undefined;
 function searchRows(){clearTimeout(findTimer);findTimer=setTimeout(()=>{page=1;void load()},300)}
 const pages=$derived(Math.max(1,Math.ceil(total/size)));
 const toggle=(id:string)=>open=open.includes(id)?open.filter(x=>x!==id):[...open,id];
 const searchable=$derived(kind!=='listings'&&kind!=='shop-orders');
 const searchHint=$derived(kind==='activity'?'Search person, action, details, address…':'Search name, number, phone…');
 // The columns each kind shows; a row's every field is a click away.
 const amount=(p:unknown)=>typeof p==='number'&&p?money(p):'—';
 const text=(v:unknown)=>v===undefined||v===null||v===''?'—':String(v);
 type Col=[string,(r:Row)=>string,boolean?];
 const docs:Col[]=[['Number',r=>text(r.code)],['Date',r=>dateLabel(r.date??'')],['Customer',r=>text(r.customerName||r.name)],['Status',r=>text(r.status)],['Amount',r=>amount(r.amountPaise),true]];
 const columns=$derived.by(():Col[]=>{switch(kind){
  case 'customers':return [['Code',r=>text(r.code)],['Name',r=>text([r.name,r.businessName].filter(Boolean).join(' · '))],['Phone',r=>text((r.phones??[]).join(', '))],['City',r=>text(r.city)],['GSTIN',r=>text(r.gstin)],['Balance',r=>amount(r.closingPaise),true]];
  case 'employees':return [['Code',r=>text(r.code)],['Name',r=>text(r.name)],['Phone',r=>text((r.phones??[]).join(', '))],['Type',r=>text(r.employeeType)],['Balance',r=>amount(r.closingPaise),true]];
  case 'products':return [['Code',r=>text(r.code)],['Name',r=>text(r.name)],['Category',r=>text(r.category)],['Metal',r=>text(r.metal)],['Sale rate',r=>amount(r.saleRatePaise),true]];
  case 'racks':return [['Code',r=>text(r.code)],['Name',r=>text(r.name)],['Items',r=>String((r.rackItems??[]).length)],['Weight',r=>r.weightMg?`${(r.weightMg/1000).toLocaleString('en-IN')} g`:'—',true]];
  case 'commodities':return [['Code',r=>text(r.code)],['Date',r=>dateLabel(r.date??'')],['Name',r=>text(r.name)],['Direction',r=>text(r.direction)],['Weight',r=>r.weightMg?`${(r.weightMg/1000).toLocaleString('en-IN')} g`:'—',true]];
  case 'expenses':return [['Number',r=>text(r.code)],['Date',r=>dateLabel(r.date??'')],['For',r=>text(r.name)],['Category',r=>text(r.category)],['Amount',r=>amount(r.amountPaise),true]];
  case 'payments':return [['Number',r=>text(r.code)],['Date',r=>dateLabel(r.date??'')],['Party',r=>text(r.customerName)],['Method',r=>text(r.method)],['Amount',r=>amount(r.amountPaise),true]];
  case 'works':case 'wages':return [['Number',r=>text(r.code)],['Date',r=>dateLabel(r.date??'')],['Employee',r=>text(r.customerName)],['Status',r=>text(r.status)],['Amount',r=>amount(r.amountPaise),true]];
  case 'listings':return [['Title',r=>text(r.title)],['Category',r=>text([r.category,r.metal].filter(Boolean).join(' · '))],['Variants',r=>String((r.variants??[]).length)],['On the shop',r=>r.active?'Yes':'Paused'],['Orders',r=>String(r.stats?.orders??0)],['From',r=>amount(r.fromPaise),true]];
  case 'activity':return [['Time',r=>r.at?new Date(String(r.at)).toLocaleString('en-IN'):'—'],['Person',r=>text([r.actor,r.actorEmail].filter(Boolean).join(' · '))],['Action',r=>text(r.action)+(r.master?' (master)':'')],['Details',r=>text(r.detail)],['Address',r=>text(r.ip)]];
  case 'shop-orders':return [['Number',r=>text(r.code)],['Date',r=>dateLabel(String(r.createdAt??''))],['Listing',r=>text(r.title)],['Seller → buyer',r=>`${r.sellerName} → ${r.buyerName}`],['Status',r=>text(r.status)],['Total',r=>amount(r.totalPaise),true]];
  default:return docs}});
 const countOf=(k:string)=>info?.counts?.[k];
</script>

<div class="grid gap-4 lg:grid-cols-[19rem_minmax(0,1fr)]">
 <aside class="grid content-start gap-2 lg:sticky lg:top-20 lg:max-h-[calc(100dvh-6rem)] lg:overflow-y-auto">
  <label class="relative"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><span class="sr-only">Find a company</span><Input class="pl-8" bind:value={q} oninput={searchCompanies} placeholder="Company, owner, company ID or GSTIN"/></label>
  <ul class="grid gap-1">
   {#each companies as c (c.id)}<li><button type="button" class={['grid w-full gap-0.5 rounded-lg border px-3 py-2 text-left transition hover:bg-muted',chosen?.id===c.id&&'border-black bg-muted']} onclick={()=>choose(c)}>
    <span class="truncate font-medium">{c.name}</span><span class="label truncate text-xs">{c.owner}{c.city?` · ${c.city}`:''}{c.gstin?` · ${c.gstin}`:''}</span></button></li>{/each}
  </ul>
  {#if finding}<p class="label flex items-center justify-center gap-2 py-4"><LoaderCircle class="size-4 animate-spin"/>Finding companies…</p>
  {:else if !companies.length}<p class="label py-4 text-center">No company matches.</p>
  {:else if more}<Button variant="outline" size="sm" onclick={()=>findCompanies(true)}>Show more companies</Button>{/if}
 </aside>

 <section class="grid min-w-0 content-start gap-3">
  {#if !chosen}<div class="grid justify-items-center gap-2 rounded-xl border border-dashed py-16 text-center"><Database class="size-8 text-muted-foreground"/><p class="font-medium">Pick a company</p><p class="label max-w-sm">See its customers, products, invoices, payments, stock, workers and its AnnexOne Shop listings and orders. Read only.</p></div>
  {:else}
   <div class="flex flex-wrap items-start gap-3 rounded-xl border p-4">
    <span class="grid size-10 shrink-0 place-items-center rounded-lg bg-black text-white"><Building2 class="size-5"/></span>
    <div class="min-w-0 flex-1"><h3 class="truncate text-lg font-semibold">{chosen.name}</h3>
     <p class="label text-sm">{[chosen.owner,chosen.email,info?.company.phone,[info?.company.city,info?.company.state].filter(Boolean).join(', '),chosen.gstin&&`GSTIN ${chosen.gstin}`].filter(Boolean).join(' · ')}</p>
     <p class="label text-xs">Company ID {chosen.id}{chosen.slug?` · ${chosen.slug}`:''}</p></div>
   </div>
   <div class="no-scrollbar -mx-1 flex gap-1.5 overflow-x-auto px-1 pb-1" role="group" aria-label="What to show">
    {#each kinds as [k,label] (k)}<Button size="sm" variant={kind===k?'default':'outline'} class="shrink-0 rounded-full" onclick={()=>pickKind(k)}>{label}{#if countOf(k)!==undefined}<span class={['ml-1 tabular-nums',kind===k?'text-white/70':'text-muted-foreground']}>{countOf(k)}</span>{/if}</Button>{/each}
   </div>
   <div class="flex flex-wrap items-center gap-2">
    {#if searchable}<label class="relative min-w-56 flex-1"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><span class="sr-only">Search</span><Input class="pl-8" bind:value={find} oninput={searchRows} placeholder={searchHint}/></label>{:else}<span class="flex-1"></span>{/if}
    <span class="label text-sm tabular-nums">{loading?'Loading…':`${total.toLocaleString('en-IN')} found`}</span>
   </div>
   <div class="overflow-x-auto rounded-xl border">
    <table class="w-full text-sm">
     <thead class="bg-muted/60 text-left"><tr>{#each columns as [h,,num] (h)}<th class={['px-3 py-2 font-medium whitespace-nowrap',num&&'text-right']}>{h}</th>{/each}<th class="w-8"></th></tr></thead>
     <tbody>
      {#each rows as r (r.id)}{@const shown=open.includes(r.id)}
       <tr class="cursor-pointer border-t hover:bg-muted/40" onclick={()=>toggle(r.id)}>{#each columns as [h,get,num] (h)}<td class={['px-3 py-2',num?'text-right whitespace-nowrap tabular-nums':'max-w-64 truncate']}>{get(r)}</td>{/each}<td class="px-2 text-muted-foreground">{#if shown}<ChevronUp class="size-4"/>{:else}<ChevronDown class="size-4"/>{/if}</td></tr>
       {#if shown}<tr class="border-t bg-muted/20"><td colspan={columns.length+1} class="p-3"><pre class="max-h-96 overflow-auto rounded-lg bg-white p-3 text-xs leading-relaxed dark:bg-card">{JSON.stringify(r,null,2)}</pre></td></tr>{/if}
      {/each}
      {#if !rows.length&&!loading}<tr><td colspan={columns.length+1} class="label px-3 py-10 text-center">Nothing here{find.trim()?` for “${find.trim()}”`:''}.</td></tr>{/if}
     </tbody>
    </table>
   </div>
   {#if pages>1}<div class="flex items-center justify-end gap-2"><span class="label text-sm">Page {page} of {pages}</span>
    <Button variant="outline" size="icon" aria-label="Page before" disabled={page<=1||loading} onclick={()=>{page--;void load()}}><ChevronLeft/></Button>
    <Button variant="outline" size="icon" aria-label="Next page" disabled={page>=pages||loading} onclick={()=>{page++;void load()}}><ChevronRight/></Button></div>{/if}
  {/if}
 </section>
</div>
