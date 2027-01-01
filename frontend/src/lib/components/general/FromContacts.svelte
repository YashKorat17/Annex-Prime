<script lang="ts">
 import { untrack } from 'svelte';
 import { BookUser, Search, Smartphone } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import { api, type Reply } from '$lib/api';
 import { stateOf, type ContactRow } from '$lib/types';
 // From contacts: the number of a new customer, or of a bill's new buyer, is taken from the company's Contacts page instead of being
 // typed again. The person picked brings every number they have, and the name, business, email and address where the form has none yet.
 // form: what the form holds now, with only the fields it has; onfill takes it back filled. tab: whom to offer (contact_list.rs):
 // "new" is everyone who is not a customer yet, so nobody is made a customer twice, and "all" is everyone.
 // On a phone whose browser can show the phone's own contacts (Chrome on Android), those can be picked from as well: the phone shows
 // them itself and gives AnnexOne only the one that is picked.
 type Key='name'|'businessName'|'phones'|'email'|'address'|'city'|'state';
 type Form=Partial<Record<Key,string>>;
 type Person=Omit<Form,'phones'>&{phones:string[]};
 let {form,onfill,tab='new'}:{form:Form;onfill:(form:Form)=>void;tab?:'new'|'all'}=$props();
 let open=$state(false);let q=$state('');let rows=$state.raw<ContactRow[]>([]);let total=$state(0);let customers=$state(0);let busy=$state(false);let error=$state('');
 const page=30;let turn=0;
 // Only the last question's answer is drawn: one that comes late, for fewer letters, is dropped.
 async function load(more=false){const mine=++turn;busy=true;error='';
  try{const r=await api<Reply<ContactRow[]>&{total:number;counts:Record<string,number>}>(`/contacts/list?${new URLSearchParams({tab,q:q.trim(),from:String(more?rows.length:0),limit:String(page)})}`);
   if(mine!==turn)return;rows=more?[...rows,...r.data]:r.data;total=r.total;customers=r.counts.customers??0}
  catch(e){if(mine===turn)error=(e as Error).message}finally{if(mine===turn)busy=false}}
 $effect(()=>{if(!open)return;void q;const wait=setTimeout(()=>untrack(()=>void load()),untrack(()=>rows.length)?200:0);return()=>clearTimeout(wait)});
 const what:Record<ContactRow['from'],string>={customers:'Customer',employees:'Employee',retail:'Retail buyer',added:'Contact'};
 // The last ten digits tell a number, with or without +91 or 0 before it.
 const digits=(p:string)=>p.replace(/\D/g,'').slice(-10);
 const list=(s='')=>s.split(',').map(x=>x.trim()).filter(Boolean);
 // What the person picked before brought: picking another one takes that back, and leaves what was typed by hand.
 let brought:Form={};
 function take(p:Person){
  const next={...form},mine:Form={};
  for(const key of ['name','businessName','email','address','city','state'] as const){
   if(!(key in form))continue;
   const has=(form[key]??'').trim(),value=key==='state'?stateOf(p.state??'')||'':(p[key]??'').trim();
   if(has&&has!==brought[key])continue;
   next[key]=value;if(value)mine[key]=value}
  const before=list(brought.phones),kept=list(form.phones).filter(x=>!before.includes(x));
  const added=p.phones.filter((x,i)=>digits(x)&&!kept.some(k=>digits(k)===digits(x))&&p.phones.findIndex(y=>digits(y)===digits(x))===i);
  next.phones=[...kept,...added].join(', ');mine.phones=added.join(', ');
  brought=mine;onfill(next);open=false;
  if(!p.phones.length)toast.warning('This contact has no number.');
 }
 // ----- the phone's own contacts -----
 interface Picked{name?:string[];tel?:string[];email?:string[]}
 const own=(navigator as Navigator&{contacts?:{select:(what:string[],how:{multiple:boolean})=>Promise<Picked[]>}}).contacts;
 const onPhone=!!own&&'ContactsManager' in window;
 async function fromPhone(){try{const [p]=await own!.select(['name','tel','email'],{multiple:false});if(p)take({name:p.name?.[0],email:p.email?.[0],phones:(p.tel??[]).map(x=>x.replace(/[^\d+\s()-]/g,'').trim()).filter(Boolean)})}catch(e){toast.error((e as Error).message||'The phone did not give the contact.')}}
</script>

<Button type="button" variant="outline" size="sm" class="justify-self-start" onclick={()=>{q='';rows=[];total=0;open=true}}><BookUser data-icon="inline-start"/>From contacts</Button>

<Dialog.Root bind:open><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Pick from contacts</Dialog.Title><Dialog.Description>{tab==='new'?'Everyone on your Contacts page who is not a customer yet.':'Everyone on your Contacts page.'} Their number is filled in, and the other details where they are still blank.</Dialog.Description></Dialog.Header>
 <div class="flex gap-2"><div class="relative min-w-0 flex-1"><Search class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/>
  <!-- Enter takes the first one found. -->
  <Input class="pl-8" type="search" aria-label="Search contacts" placeholder="Name, number, business or city" maxlength={100} autocomplete="off" bind:value={q} onkeydown={e=>{if(e.key!=='Enter')return;e.preventDefault();if(!busy&&q.trim()&&rows[0])take(rows[0])}}/></div>
  {#if onPhone}<Button type="button" variant="outline" onclick={fromPhone}><Smartphone data-icon="inline-start"/>This phone</Button>{/if}</div>
 {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
 <ul class="-mx-2 grid max-h-[50vh] content-start overflow-y-auto" aria-label="Contacts" aria-busy={busy}>
  {#each rows as p (p.who)}<li><button type="button" class="hover:bg-muted focus-visible:bg-muted grid w-full gap-0.5 rounded-md px-2 py-2 text-left outline-none" onclick={()=>take(p)}>
   <span class="flex items-baseline justify-between gap-2"><span class="truncate font-medium" translate="no">{p.name||p.businessName||p.phones[0]}</span><span class="label shrink-0 text-xs">{p.about||what[p.from]}</span></span>
   <span class="label truncate" translate="no">{[p.phones.join(', '),p.name?p.businessName:'',p.city].filter(Boolean).join(' · ')||p.email}</span></button></li>
  {:else}{#if busy}{#each {length:4} as _,i (i)}<li class="px-2 py-1.5"><Skeleton class="h-10 w-full"/></li>{/each}{:else if !error}<li class="label px-2 py-8 text-center">{q.trim()?'Nobody found.':'No contacts yet.'}{#if tab==='new'&&customers} {customers===1?'1 customer matches':`${customers} customers match`}: {customers===1?'that one is':'those are'} on your list already.{/if}</li>{/if}{/each}
 </ul>
 {#if rows.length<total}<Button type="button" variant="outline" size="sm" class="justify-self-center" disabled={busy} onclick={()=>load(true)}>Show more ({total-rows.length})</Button>{/if}
</Dialog.Content></Dialog.Root>
