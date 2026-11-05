<script lang="ts">
 import { onMount, tick, untrack } from 'svelte';
 import { ArrowLeft, Search, Plus, Menu, LogOut, PanelLeft, ChevronRight, Keyboard, Settings as SettingsIcon, Building2, Check } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Toaster } from '$lib/components/ui/sonner';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Alert from '$lib/components/ui/alert';
 import { WorkspaceStore } from '$lib/workspace.svelte';
 import { onSignedOut, type Reply } from '$lib/api';
 import { route, go } from '$lib/router.svelte';
 import { canSettle, canWrite, kindLabels, kindPath, pathKind, metalsOfRecord, printsPDF, businessTypes, maxFirms, type Kind, type ERPRecord, type User, type Metal } from '$lib/types';
 import { title as titleCase, upper, patterns, validPhone, validGSTIN } from '$lib/validate';
 import Sidebar from '$lib/components/Sidebar.svelte';
 import AuthPage from '$lib/components/AuthPage.svelte';
 import Dashboard from '$lib/components/Dashboard.svelte';
 import Records from '$lib/components/Records.svelte';
 import RecordForm from '$lib/components/RecordForm.svelte';
 import RecordDetail from '$lib/components/RecordDetail.svelte';
 import CustomerStatement from '$lib/components/CustomerStatement.svelte';
 import ActivityLog from '$lib/components/ActivityLog.svelte';
 import Team from '$lib/components/Team.svelte';
 import Files from '$lib/components/Files.svelte';
 import Backups from '$lib/components/Backups.svelte';
 import SettingsPage from '$lib/components/SettingsPage.svelte';
 import GlobalSearch from '$lib/components/GlobalSearch.svelte';
 import Statistics from '$lib/components/Statistics.svelte';
 import RackAlerts from '$lib/components/RackAlerts.svelte';
 import Notices from '$lib/components/Notices.svelte';
 import Aes from '$lib/components/Aes.svelte';
 import Links from '$lib/components/Links.svelte';
 import CareDesk from '$lib/components/CareDesk.svelte';
 import Scanner from '$lib/components/Scanner.svelte';
 import MarginerPage from '$lib/components/MarginerPage.svelte';
 const store=new WorkspaceStore();
 let ready=$state(false);let busy=$state(false);let loadError=$state('');
 let menu=$state(false);let collapsed=$state(false);
 try{collapsed=localStorage.getItem('annexprime-sidebar')==='collapsed'}catch{/* no storage */}
 let statementOpen=$state(false);let teamOpen=$state(false);let searchOpen=$state(false);let keysOpen=$state(false);
 // Firms: an owner's account runs up to 5 businesses, each with its own GSTIN and books; the account menu switches between them.
 let firmOpen=$state(false);let firmError=$state('');
 async function chooseFirm(id:string){if(id===store.company.id)return;try{await store.switchFirm(id)}catch(e){toast.error((e as Error).message)}}
 async function addFirm(e:SubmitEvent){e.preventDefault();firmError='';const f=Object.fromEntries(new FormData(e.currentTarget as HTMLFormElement)) as Record<string,string>;
  if(!validPhone(f.phone)){firmError='Enter a valid phone number: 7–15 digits.';return}
  if(!validGSTIN(f.gstin)){firmError='GSTIN must be 15 characters, like 24ABCDE1234F1Z5.';return}
  busy=true;try{const reply=await store.addFirm(f);firmOpen=false;toast.success(reply.message,{action:{label:'Switch to it',onClick:()=>void chooseFirm((reply.data as {id:string}).id)}})}catch(err){firmError=(err as Error).message}finally{busy=false}}
 const pages=['scanner','statistics','files','backups','team','activity','settings','links','care','marginer'] as const;
 const pageTitles:Record<string,string>={scanner:'Scanner',statistics:'Statistics',files:'Files',backups:'Backups',team:'Team',activity:'Activity log',settings:'Settings',aes:'Annex Ecosystem',links:'Links',care:'Customer care',marginer:'Cost marginer'};
 type View={page:'overview'|'missing'|(typeof pages)[number]}|{page:'list';kind:Kind}|{page:'form';kind:Kind;id?:string;invoice?:string}|{page:'detail';kind:Kind;id:string}|{page:'aes';bill?:string};
 // /customers · /customers/new · /payments/new/<invoice id> · /customers/<id> · /customers/<id>/edit · /aes · /aes/<invoice id>
 let view=$derived.by<View>(()=>{const [a,b,c]=route.path.split('/').filter(Boolean);if(!a)return {page:'overview'};if(a==='aes')return {page:'aes',bill:b};const kind=pathKind(a);
  if(kind){if(b==='new')return {page:'form',kind,invoice:c};if(b&&c==='edit')return {page:'form',kind,id:b};if(b)return {page:'detail',kind,id:b};return {page:'list',kind}}
  return (pages as readonly string[]).includes(a)&&!b?{page:a as (typeof pages)[number]}:{page:'missing'}});
 let record=$derived('id' in view&&view.id?store.records.find(x=>x.id===view.id&&x.kind===view.kind):undefined);
 // Opening a gold or silver record (from search, a link or a scan) switches the app to its metal.
 $effect(()=>{const r=record,ms=r?metalsOfRecord(r):[];if(ms.length&&!ms.includes(untrack(()=>store.metal)))store.setMetal(ms[0])});
 // Switching metal on a record of the other metal goes to that module's list.
 function chooseMetal(m:Metal){store.setMetal(m);const ms=record?metalsOfRecord(record):[];if(record&&ms.length&&!ms.includes(m))go(`/${kindPath(record.kind)}`)}
 let user=$derived(store.user);
 let isAdmin=$derived(!!user&&['owner','admin'].includes(user.role));
 const authPaths:Record<string,'login'|'register'|'forgot'>={'/login':'login','/register':'register','/forgot-password':'forgot'};
 let authMode=$derived(authPaths[route.path]);
 // Signed-out people see only the sign-in pages; signed-in people skip them.
 $effect(()=>{if(!ready)return;if(!user&&!authMode)go('/login'+(route.path!=='/'?`?next=${encodeURIComponent(route.path)}`:''),true);else if(user&&authMode)go(/^\/(?![/\\])/.test(route.query.get('next')??'')?route.query.get('next')!:'/',true)});
 let crumbs=$derived.by(()=>{const c:{label:string;href?:string}[]=[];if(view.page==='overview')return [{label:'Overview'}];if(view.page==='missing')return [{label:'Not found'}];
  if('kind' in view){const k=kindLabels[view.kind];c.push({label:k.many,href:`/${kindPath(view.kind)}`});if(view.page==='form')c.push({label:view.id?`Edit ${record?.code||k.one.toLowerCase()}`:`New ${k.one.toLowerCase()}`});if(view.page==='detail')c.push({label:record?.name&&!['invoices','estimates','payments','orders'].includes(view.kind)?record.name:record?.code||'Record'});return c}
  return [{label:pageTitles[view.page]}]});
 let title=$derived(crumbs.at(-1)!.label);
 $effect(()=>{document.title=`${!user&&authMode?{login:'Sign in',register:'Register',forgot:'Reset password'}[authMode]:title} · AnnexPrime`});
 // ?print=1 (the Print action in lists) prints the record once its page has drawn; documents print as their PDF.
 $effect(()=>{const r=record;if(view.page==='detail'&&r&&route.query.get('print')){go(route.path,true);if(printsPDF(r))void import('$lib/pdf').then(p=>p.printRecordPDF(r,store.company,store.records,store.metal)).catch(e=>toast.error((e as Error).message));else void tick().then(()=>setTimeout(print,300))}});
 onMount(()=>{
  onSignedOut(()=>{if(store.user){store.signedOut();toast.error('Your session ended. Please sign in again.')}});
  store.init().catch(e=>loadError=(e as Error).message).finally(()=>ready=true);
  const key=(e:KeyboardEvent)=>{
   if(!store.user)return;
   if((e.metaKey||e.ctrlKey)&&e.key==='k'){e.preventDefault();searchOpen=true;return}
   const typing=(e.target as HTMLElement).closest?.('input,textarea,select,[contenteditable]');
   if(!typing&&!e.altKey&&!e.ctrlKey&&!e.metaKey){
    if(e.key==='?'){e.preventDefault();keysOpen=true}
    else if(e.key==='/'){const box=document.querySelector<HTMLInputElement>('main input[aria-label^="Search"]');if(box){e.preventDefault();box.focus()}}
    return;
   }
   if(!e.altKey||e.ctrlKey||e.metaKey)return;
   // Alt+N: a new record of this module; Alt+I, P, O, M: invoices, payments, orders, metal stock.
   const to=({KeyI:'/invoices',KeyP:'/payments',KeyO:'/orders',KeyM:'/metal-stock'} as Record<string,string>)[e.code];
   const fresh='kind' in view&&canWrite(store.user.role,view.kind)?view.kind:newKind;
   if(to){e.preventDefault();go(to)}else if(e.code==='KeyN'&&fresh){e.preventDefault();go(`/${kindPath(fresh)}/new`)}
  };
  const sync=()=>{if(document.visibilityState==='visible')store.sync()};
  addEventListener('keydown',key);addEventListener('focus',sync);document.addEventListener('visibilitychange',sync);
  return()=>{removeEventListener('keydown',key);removeEventListener('focus',sync);document.removeEventListener('visibilitychange',sync)};
 });
 // A form lists customers, products and racks: it opens on fresh ones, never on any deleted elsewhere.
 $effect(()=>{if(view.page==='form')untrack(()=>store.sync())});
 function toggleSidebar(){collapsed=!collapsed;try{localStorage.setItem('annexprime-sidebar',collapsed?'collapsed':'open')}catch{/* no storage */}}
 // Runs an API call, shows its message, and returns whether it worked.
 async function run(call:()=>Promise<Reply|unknown>,fallback='Saved'){busy=true;try{const r=await call();toast.success((r as Reply)?.message||fallback);return true}catch(e){toast.error((e as Error).message);throw e}finally{busy=false}}
 async function save(r:ERPRecord|ERPRecord[]){if(view.page!=='form')return;const {kind}=view;const editing=!!view.id;let saved=undefined as ERPRecord|undefined;
  await run(async()=>{if(Array.isArray(r))return store.createMany(kind,r);const reply=await (editing?store.update(r):store.create(kind,r));saved=reply.data;return reply});
  // A retail bill goes straight on to taking its payment; work added from an employee's page goes back there.
  go(saved?.type==='retail'?`/invoices/${saved.id}?pay=1`:editing?`/${kindPath(kind)}/${view.id}`:route.query.has('employee')?`/employees/${saved?.customerId}`:`/${kindPath(kind)}`)}
 async function action(name:'issue'|'convert'|'stock'|'shift'|'status'|'archive',payload?:unknown,target?:ERPRecord){const r=target||record;if(!r)return;
  const reply=await store.action(r,name,payload).catch(e=>{toast.error((e as Error).message);throw e});toast.success(reply.message);
  if(name==='archive'&&!target)go(`/${kindPath(r.kind)}`);if(name==='convert'){const inv=reply.data as ERPRecord|undefined;go(inv?.id?`/invoices/${inv.id}`:'/invoices')}}
 async function logout(){try{await store.logout();toast.success('Signed out')}catch(e){toast.error((e as Error).message)}go('/login')}
 async function addMember(e:SubmitEvent){e.preventDefault();const f=new FormData(e.currentTarget as HTMLFormElement);if(await run(()=>store.addUser({name:String(f.get('name')),email:String(f.get('email')),password:String(f.get('password')),role:String(f.get('role'))})).catch(()=>false))teamOpen=false}
 const shortcuts:[string,[string,string][]][]=[
  ['Anywhere',[['Ctrl+K','Search'],['Alt+N','New record of this module'],['Alt+I','Invoices'],['Alt+P','Payments'],['Alt+O','Orders'],['Alt+M','Metal stock'],['/','Search this list'],['?','These shortcuts']]],
  ['Invoices, orders and estimates',[['F2','Product search'],['F4','Customer or supplier'],['Enter','Add the line (in weight, touch, wastage or rate)'],['Alt+L','Add the line'],['F8','Scan with phone'],['Alt+S Ctrl+Enter','Save']]],
  ['Payments',[['F4','Customer or vendor'],['Alt+1','Cash row'],['Alt+2','Fine row'],['Alt+3','Fine cut row'],['Alt+R','Received or paid'],['Alt+S','Record payment']]],
  ['Metal stock',[['Alt+R','Add or remove'],['Alt+S','Save']]],
 ];
 let newKind=$derived(view.page==='list'&&user&&canWrite(user.role,view.kind)?view.kind:view.page==='overview'&&user&&canWrite(user.role,'invoices')?'invoices' as Kind:undefined);
</script>

<Toaster position="bottom-right" closeButton/>
{#if !ready}<div class="grid min-h-dvh place-items-center"><div class="flex items-center gap-2.5"><img src="/brand.svg" alt="" class="size-7 animate-pulse"/><span class="label">Loading AnnexPrime…</span></div></div>
{:else if !user}
 {#if authMode}<AuthPage mode={authMode} authenticate={async auth=>{await store.authenticate(auth);toast.success(auth.message||`Signed in to ${auth.company.name}`)}}/>{/if}
{:else}
<Sidebar {user} company={store.company} {collapsed} open={menu} close={()=>menu=false}/>
<div class={['flex min-h-dvh flex-col transition-[padding] duration-200',collapsed?'md:pl-16':'md:pl-64']}>
 <header class="no-print sticky top-0 z-20 flex h-14 items-center gap-2 border-b bg-white/95 px-4 backdrop-blur md:px-6">
  <Button variant="ghost" size="icon" class="md:hidden" aria-label="Open menu" onclick={()=>menu=true}><Menu/></Button>
  <Button variant="ghost" size="icon" class="hidden md:inline-flex" aria-label={collapsed?'Expand sidebar':'Collapse sidebar'} onclick={toggleSidebar}><PanelLeft/></Button>
  <nav aria-label="Breadcrumb" class="min-w-0"><ol class="flex min-w-0 items-center gap-1">{#each crumbs as c,i}<li class={['flex min-w-0 items-center gap-1',i<crumbs.length-1&&'hidden sm:flex']}>{#if i>0}<ChevronRight class="text-muted-foreground size-4 shrink-0"/>{/if}{#if c.href&&i<crumbs.length-1}<a href={c.href} class="label truncate text-sm hover:text-black">{c.label}</a>{:else}<h1 class="truncate text-base font-semibold">{c.label}</h1>{/if}</li>{/each}</ol></nav>
  <div class="ml-auto flex items-center gap-2">
   <!-- A company that works in one metal (Settings) has no switch, only its metal. -->
   {#if store.settings.oneMetal}<span class="flex shrink-0 items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs font-semibold sm:text-sm" title={`This business works in ${store.metal.toLowerCase()} (Settings)`}><span class={['metal-dot',store.metal.toLowerCase()]}></span>{store.metal}</span>
   <!-- Up to three metals fit as buttons; more (imitation metals added in Settings) go in a list. -->
   {:else if store.settings.metals.length>3}<label class="flex shrink-0 items-center gap-1.5 rounded-lg border px-2 py-1 text-xs font-semibold sm:text-sm"><span class={['metal-dot',store.metal.toLowerCase()]}></span><span class="sr-only">Commodity</span><select class="bg-transparent outline-none" value={store.metal} onchange={e=>chooseMetal(e.currentTarget.value)}>{#each store.settings.metals as m (m.name)}<option value={m.name}>{m.name}{m.type==='imitation'?' · imitation':''}</option>{/each}</select></label>
   {:else}<div class="flex shrink-0 rounded-lg border p-0.5" role="radiogroup" aria-label="Commodity">{#each store.settings.metals.map(x=>x.name) as m}<button type="button" role="radio" aria-checked={store.metal===m} title={`Work in ${m.toLowerCase()}`} class={['flex items-center gap-1.5 rounded-md px-2 py-1 text-xs font-semibold sm:px-2.5 sm:text-sm',store.metal===m?'bg-black text-white':'text-muted-foreground hover:bg-muted hover:text-black']} onclick={()=>chooseMetal(m)}><span class={['metal-dot',m.toLowerCase()]}></span>{m}</button>{/each}</div>{/if}
   <Button variant="outline" onclick={()=>searchOpen=true} aria-label="Search"><Search data-icon="inline-start"/><span class="hidden sm:inline">Search</span><kbd class="label hidden lg:inline">Ctrl K</kbd></Button>
   {#if newKind}<Button href={`/${kindPath(newKind)}/new`}><Plus data-icon="inline-start"/><span class="hidden sm:inline">New {kindLabels[newKind].one.toLowerCase()}</span><span class="sm:hidden">New</span></Button>{/if}
   <RackAlerts records={store.view} company={store.company} writable={canWrite(user.role,'racks')} remove={r=>action('archive',undefined,r)}/>
   <Notices {store}/>
   <details class="relative" onfocusout={e=>{const d=e.currentTarget;if(!d.contains(e.relatedTarget as Node))d.open=false}}>
    <summary class="grid size-9 cursor-pointer list-none place-items-center rounded-full border bg-muted text-xs font-semibold [&::-webkit-details-marker]:hidden" aria-label="Account menu">{user.name.split(/\s+/).map(w=>w[0]).join('').slice(0,2).toUpperCase()}</summary>
    <div class="absolute right-0 mt-2 w-60 rounded-md border bg-white p-1 shadow-lg">
     <div class="border-b px-2.5 py-2"><div class="truncate font-medium">{user.name}</div><div class="label truncate">{user.email}</div><div class="label capitalize">{user.role} · {store.company.name}</div></div>
     {#if store.firms.length}<div class="border-b py-1" role="group" aria-label="Firms"><div class="label px-2.5 py-1">Firms · {store.firms.length} of {maxFirms}</div>
      {#each store.firms as f (f.id)}<button class="flex w-full items-center gap-2 rounded px-2.5 py-1.5 text-left hover:bg-muted" aria-current={f.id===store.company.id} onclick={()=>chooseFirm(f.id)}>{#if f.id===store.company.id}<Check class="size-4 shrink-0"/>{:else}<Building2 class="text-muted-foreground size-4 shrink-0"/>{/if}<span class="min-w-0 flex-1"><span class="block truncate">{f.name}</span><span class="label block truncate">{f.gstin||'No GSTIN'}{f.main?' · main':''}</span></span></button>{/each}
      {#if store.firms.length<maxFirms}<button class="flex w-full items-center gap-2 rounded px-2.5 py-1.5 text-left hover:bg-muted" onclick={e=>{(e.currentTarget.closest('details') as HTMLDetailsElement).open=false;firmError='';firmOpen=true}}><Plus class="size-4"/>Add firm</button>{/if}
     </div>{/if}
     <a href="/settings" class="flex items-center gap-2 rounded px-2.5 py-2 hover:bg-muted" onclick={e=>(e.currentTarget.closest('details') as HTMLDetailsElement).open=false}><SettingsIcon class="size-4"/>Settings</a>
     <button class="flex w-full items-center gap-2 rounded px-2.5 py-2 text-left hover:bg-muted" onclick={e=>{(e.currentTarget.closest('details') as HTMLDetailsElement).open=false;keysOpen=true}}><Keyboard class="size-4"/>Keyboard shortcuts<kbd class="label ml-auto">?</kbd></button>
     <button class="flex w-full items-center gap-2 rounded px-2.5 py-2 text-left hover:bg-muted" onclick={logout}><LogOut class="size-4"/>Sign out</button>
    </div>
   </details>
  </div>
 </header>
 <!-- Weights draw with the company's decimals; a change in Settings redraws the page. -->
 {#key store.weightFormat}<main class="mx-auto w-full max-w-7xl flex-1 p-4 md:p-6">
  {#if loadError}<Alert.Root variant="destructive" class="mb-4"><Alert.Title>Could not load the workspace</Alert.Title><Alert.Description>{loadError}</Alert.Description></Alert.Root>{/if}
  {#if view.page==='overview'}<Dashboard records={store.view} company={store.company} metal={store.metal}/>
  {:else if view.page==='list'}{#key view.kind}<Records kind={view.kind} records={store.view} company={store.company} metal={store.metal} writable={canWrite(user.role,view.kind)} search={(q:string)=>store.search(q,view.page==='list'?view.kind:undefined)} remove={r=>action('archive',undefined,r)} removeMany={rows=>store.removeMany(rows)} bulkEdit={(edit,kind)=>store.bulkEdit(edit,kind)} {store} settleable={canSettle(user.role,view.kind)}/>{/key}
  {:else if view.page==='form'}
   {@const v=view}
   <div class={['mx-auto grid gap-3',['invoices','estimates','orders','payments'].includes(v.kind)?'max-w-6xl':'max-w-4xl']}>
    <Button variant="ghost" size="sm" class="no-print justify-self-start" href={v.id?`/${kindPath(v.kind)}/${v.id}`:`/${kindPath(v.kind)}`}><ArrowLeft data-icon="inline-start"/>Back</Button>
    {#if !canWrite(user.role,v.kind)}<p>Your role does not allow this action.</p>
    {:else if v.id&&!record}<p>This record was not found. It may have been deleted.</p>
    {:else}{#key `${v.kind}/${v.id}/${v.invoice}/${store.metal}/${route.query.has('retail')}`}<RecordForm kind={v.kind} records={store.records} company={store.company} metal={store.metal} {busy} submit={save} editing={!!record} addImage={(f:File)=>store.addImage(f)} addCustomer={async c=>(await store.create('customers',c)).data} findBusiness={q=>store.findAes(q)} initial={record||(v.invoice?{invoiceId:v.invoice} as ERPRecord:undefined)}/>{/key}{/if}
   </div>
  {:else if view.page==='detail'}
   {#if record}<div class="mx-auto grid max-w-5xl gap-3"><Button variant="ghost" size="sm" class="no-print justify-self-start" href={`/${kindPath(record.kind)}`}><ArrowLeft data-icon="inline-start"/>{kindLabels[record.kind].many}</Button>
    <section class="rounded-lg border bg-white p-4 md:p-6 print:border-0 print:p-0">{#key record.id}<RecordDetail {record} records={store.records} company={store.company} metal={store.metal} {busy} writable={canWrite(user.role,record.kind)} {action} statement={()=>statementOpen=true} comment={(r,text)=>run(()=>store.comment(r,text))} pay={p=>run(()=>store.pay(p))} {store} settleable={canSettle(user.role,record.kind)} settle={r=>run(()=>store.settle(r))}/>{/key}</section></div>
   {:else}<div class="grid justify-items-center gap-3 py-16 text-center"><p class="font-medium">This record was not found. It may have been deleted.</p><Button variant="outline" href={`/${kindPath(view.kind)}`}>Back to {kindLabels[view.kind].many.toLowerCase()}</Button></div>{/if}
  {:else if view.page==='aes'}<Aes {store} id={view.bill} writable={canWrite(user.role,'invoices')}/>
  {:else if view.page==='links'}<Links {store} role={user.role}/>
  {:else if view.page==='care'}{#if canWrite(user.role,'customers')}<CareDesk {store}/>{:else}<p>Your role does not allow this.</p>{/if}
  {:else if view.page==='statistics'}<Statistics records={store.view} company={store.company} metal={store.metal}/>
  {:else if view.page==='scanner'}<Scanner records={store.records}/>
  {:else if view.page==='marginer'}<MarginerPage {store} writable={canWrite(user.role,'products')}/>
  {:else if view.page==='files'}<Files {store} writable={canWrite(user.role,'files')}/>
  {:else if view.page==='backups'}{#if user.role==='owner'}<Backups {store} owner/>{:else}<p>Only the company's main account can use backups.</p>{/if}
  {:else if view.page==='team'}{#if isAdmin}<Team users={store.data.team} current={user} add={()=>teamOpen=true} toggle={(u:User)=>run(()=>store.toggleUser(u))} {busy}/>{:else}<p>Ask your company owner to manage team access.</p>{/if}
  {:else if view.page==='activity'}<ActivityLog events={store.data.audit} live canRead={isAdmin}/>
  {:else if view.page==='settings'}<SettingsPage {store} canEdit={isAdmin} {logout}/>
  {:else}<div class="grid justify-items-center gap-3 py-16 text-center"><p class="text-4xl font-semibold">404</p><p>This page does not exist.</p><Button href="/">Go to overview</Button></div>{/if}
 </main>{/key}
 <footer class="no-print border-t bg-white px-4 py-3 md:px-6">
  <div class="mx-auto flex max-w-7xl flex-wrap items-center justify-between gap-x-4 gap-y-1 text-xs text-muted-foreground">
   <span>© {new Date().getFullYear()} {store.company.name} · Powered by AnnexPrime</span>
   <span class="flex flex-wrap items-center gap-x-3"><span class="inline-flex items-center gap-1.5"><span class="size-1.5 rounded-full bg-black"></span>Connected</span><span>Company ID {store.company.slug}</span><a href="/settings" class="hover:text-black">Settings</a>{#if isAdmin}<a href="/backups" class="hover:text-black">Backups</a>{/if}</span>
  </div>
 </footer>
</div>

<Dialog.Root bind:open={statementOpen}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-4xl"><Dialog.Header><Dialog.Title>Account statement</Dialog.Title><Dialog.Description>Opening amount, invoices, payments and running balance.</Dialog.Description></Dialog.Header>{#if record?.kind==='customers'}<CustomerStatement customer={record} company={store.company} records={store.records} metal={store.metal}/>{/if}</Dialog.Content></Dialog.Root>
<Dialog.Root bind:open={teamOpen}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Add team member</Dialog.Title><Dialog.Description>Share the initial password with them privately. They can change it with “Forgot password”.</Dialog.Description></Dialog.Header><form class="grid gap-4" onsubmit={addMember}><label class="grid gap-1.5"><span class="label">Full name</span><Input name="name" required minlength={2} maxlength={100} oninput={titleCase}/></label><label class="grid gap-1.5"><span class="label">Email</span><Input name="email" type="email" required maxlength={254}/></label><label class="grid gap-1.5"><span class="label">Role</span><select class="select" name="role"><option value="staff">Staff: customers, estimates, orders, files</option><option value="accountant">Accountant: sales, finance, files</option><option value="manager">Manager: all business modules</option><option value="viewer">Viewer: read only</option>{#if user.role==='owner'}<option value="admin">Administrator: business and team</option>{/if}</select></label><label class="grid gap-1.5"><span class="label">Initial password (8–72 characters)</span><Input name="password" type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label><Button type="submit" disabled={busy}>{busy?'Adding…':'Add member'}</Button></form></Dialog.Content></Dialog.Root>
<Dialog.Root bind:open={firmOpen}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl"><Dialog.Header><Dialog.Title>Add firm</Dialog.Title><Dialog.Description>Another business on your account (up to {maxFirms}), with its own GSTIN, details, logo, settings, team and books. You sign in once and switch firms from this menu.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={addFirm}><fieldset class="grid gap-4 sm:grid-cols-2" disabled={busy}>
  <label class="grid gap-1.5 sm:col-span-2"><span class="label">Firm name</span><Input name="name" required minlength={2} maxlength={100} oninput={titleCase} placeholder="Shreeji Silver"/></label>
  <label class="grid gap-1.5"><span class="label">Business type</span><select class="select" name="businessType">{#each businessTypes as t}<option selected={t===store.company.businessType}>{t}</option>{/each}</select></label>
  <label class="grid gap-1.5"><span class="label">Business email (yours, or one only this firm uses)</span><Input name="email" type="email" required maxlength={254} value={user.email}/></label>
  <label class="grid gap-1.5"><span class="label">Phone</span><Input name="phone" type="tel" required pattern={patterns.phone} value={store.company.phone??''}/></label>
  <label class="grid gap-1.5"><span class="label">GSTIN (optional, its own)</span><Input name="gstin" pattern={patterns.gstin} maxlength={15} oninput={upper}/></label>
  <label class="grid gap-1.5"><span class="label">PAN (optional)</span><Input name="pan" pattern={patterns.pan} maxlength={10} oninput={upper}/></label>
  <label class="grid gap-1.5"><span class="label">PIN code</span><Input name="pincode" required pattern={patterns.pincode} inputmode="numeric" maxlength={6} value={store.company.pincode??''}/></label>
  <label class="grid gap-1.5 sm:col-span-2"><span class="label">Address</span><Input name="address" required minlength={5} maxlength={500} value={store.company.address??''}/></label>
  <label class="grid gap-1.5"><span class="label">City</span><Input name="city" required minlength={2} maxlength={80} oninput={titleCase} value={store.company.city??''}/></label>
  <label class="grid gap-1.5"><span class="label">State</span><Input name="state" required minlength={2} maxlength={80} oninput={titleCase} value={store.company.state??''}/></label>
 </fieldset>
 {#if firmError}<p class="text-destructive" role="alert">{firmError}</p>{/if}
 <Button type="submit" disabled={busy}>{busy?'Adding…':'Add firm'}</Button></form></Dialog.Content></Dialog.Root>
<Dialog.Root bind:open={keysOpen}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg"><Dialog.Header><Dialog.Title>Keyboard shortcuts</Dialog.Title><Dialog.Description>Alt shortcuts work anywhere; F keys and Alt S on a form.</Dialog.Description></Dialog.Header>
 {#each shortcuts as [group,rows]}<section class="grid gap-1"><h3 class="label font-medium tracking-wide uppercase">{group}</h3><dl class="grid gap-1">{#each rows as [keys,what]}<div class="flex items-center justify-between gap-3 border-b py-1 last:border-0"><dt>{what}</dt><dd class="flex shrink-0 gap-1">{#each keys.split(' ') as k}<kbd class="rounded border bg-muted px-1.5 py-0.5 text-xs font-medium">{k.replaceAll('_',' ')}</kbd>{/each}</dd></div>{/each}</dl></section>{/each}
</Dialog.Content></Dialog.Root>
<GlobalSearch {store} {user} bind:open={searchOpen}/>
{/if}
