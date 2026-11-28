<script lang="ts">
 import { fit } from '$lib/fit';
 import { onMount } from 'svelte';
 import { Pencil, Plus, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import * as Dialog from '$lib/components/ui/dialog';
 import { deletePlan, rootPlans, savePlan, saveSiteFlags, siteFlags, type PlanInput, type PlanList } from '$lib/root';
 import { money, type Plan } from '$lib/types';
 import RootPayments from './RootPayments.svelte';
 // Plans: each opens some of AnnexOne's features, with limits on team members and companies. Accounts without a live subscription
 // are on the default plan; while none is marked default they keep every feature. The API checks every call against the plan.
 let {locked}:{locked:(e:unknown)=>boolean}=$props();
 let list=$state<PlanList|null>(null);let loading=$state(true);let busy=$state(false);
 async function load(){loading=true;try{list=await rootPlans()}catch(e){if(!locked(e))toast.error((e as Error).message)}finally{loading=false}}
 onMount(load);
 // The Plans page (the site's /plans and its links) shows only when root turns it on: once PhonePe or a bank account (RootPayments) takes a plan's price.
 let plansPage=$state<boolean|null>(null);let pageBusy=$state(false);
 onMount(()=>{siteFlags().then(f=>plansPage=f.plansPage).catch(()=>plansPage=false)});
 async function setPlansPage(on:boolean){pageBusy=true;try{const r=await saveSiteFlags({plansPage:on});plansPage=r.data.plansPage;toast.success(r.message)}catch(e){if(!locked(e))toast.error((e as Error).message)}finally{pageBusy=false}}
 let groups=$derived(list?[...new Set(list.features.map(f=>f.group))].map(g=>({name:g,features:list!.features.filter(f=>f.group===g)})):[]);
 const label=(key:string)=>list?.features.find(f=>f.key===key)?.label??key;
 // The form keeps the price in rupees as typed; the API stores paise.
 type Form=Omit<PlanInput,'pricePaise'|'features'>&{rupees:string;features:string[]};
 const blank=():Form=>({name:'',about:'',rupees:'0',days:30,features:[],maxUsers:0,maxCompanies:0,storageMb:200,default:false,active:true});
 let editing=$state<string|null>(null);let form=$state<Form>(blank());
 function edit(p?:Plan){editing=p?.id??'';form=p?{name:p.name,about:p.about,rupees:String(p.pricePaise/100),days:p.days,features:[...(p.features??[])],maxUsers:p.maxUsers,maxCompanies:p.maxCompanies,storageMb:p.storageMb??200,default:p.default,active:p.active}:blank()}
 const has=(key:string)=>form.features.includes(key);
 function tick(key:string,on:boolean){form.features=on?[...form.features.filter(k=>k!==key),key]:form.features.filter(k=>k!==key)}
 function tickAll(keys:string[],on:boolean){form.features=on?[...new Set([...form.features,...keys])]:form.features.filter(k=>!keys.includes(k))}
 async function save(e:SubmitEvent){e.preventDefault();if(editing===null)return;const rupees=Number(form.rupees);if(!Number.isFinite(rupees)||rupees<0){toast.error('Enter a price of ₹0 or more');return}
  busy=true;try{const {rupees:_,...rest}=form;toast.success((await savePlan(editing,{...rest,name:form.name.trim(),about:form.about.trim(),pricePaise:Math.round(rupees*100),days:Number(form.days)||0,maxUsers:Number(form.maxUsers)||0,maxCompanies:Number(form.maxCompanies)||0,storageMb:Number(form.storageMb)||0})).message);editing=null;await load()}catch(err){if(!locked(err))toast.error((err as Error).message)}finally{busy=false}}
 let removing=$state<Plan|null>(null);
 async function remove(p:Plan){busy=true;try{toast.success((await deletePlan(p.id)).message);removing=null;await load()}catch(e){if(!locked(e))toast.error((e as Error).message)}finally{busy=false}}
</script>

<div class="grid gap-4">
 <section class="flex flex-wrap items-center gap-3 rounded-lg border p-4">
  <div class="grid min-w-0 flex-1 gap-1"><span class="font-medium">Plans page</span><span class="label">{plansPage?'Shown: the site and the workspace list the plans left on at /plans, with links to it.':'Hidden: /plans says plans are not open yet, and no menu or footer links to it. Turn it on once PhonePe or a bank account below takes the price.'}</span></div>
  <label class="flex items-center gap-2"><Checkbox checked={!!plansPage} disabled={plansPage===null||pageBusy} onCheckedChange={v=>setPlansPage(v)}/>Show the Plans page</label>
 </section>
 <RootPayments {locked}/>
 <div class="flex flex-wrap items-start justify-between gap-3">
  <p class="label max-w-3xl">Customers, products, metal stock, settlements, settings and devices are in every plan. Accounts without a live subscription are on the <b>default</b> plan; {list?.plans.some(p=>p.default)?'new sign-ups and ended subscriptions go to it.':'while no plan is the default, they keep every feature, as before plans.'} A plan changed here reaches every account within half a minute.</p>
  <Button onclick={()=>edit()}><Plus data-icon="inline-start"/>New plan</Button>
 </div>
 {#if list?.plans.length}<div class="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
  {#each list.plans as p (p.id)}<section class="grid content-start gap-2 rounded-lg border p-4">
   <div class="flex items-start justify-between gap-2"><div><h3 class="font-semibold">{p.name}</h3><div use:fit class="text-lg font-semibold tabular-nums">{p.pricePaise?money(p.pricePaise):'Free'}<span class="label font-normal">{p.days?` · ${p.days} days`:' · no end'}</span></div></div><div class="flex flex-wrap justify-end gap-1">{#if p.default}<Badge>Default</Badge>{/if}<Badge variant="outline">{p.active?'On':'Off'}</Badge></div></div>
   {#if p.about}<p class="label">{p.about}</p>{/if}
   <p class="text-sm">{(p.features??[]).length} of {list.features.length} features{#if (p.features??[]).length}: {(p.features??[]).map(label).join(', ')}{/if}</p>
   <p class="label">{p.maxUsers?`Up to ${p.maxUsers} team members`:'Any number of team members'} · {p.maxCompanies?`up to ${p.maxCompanies} compan${p.maxCompanies===1?'y':'ies'}`:`up to ${list.maxCompanies} companies`} · {p.storageMb&&p.storageMb<0?'Unlimited storage':`${p.storageMb||200} MB storage`} · {list.accounts[p.id]??0} account{(list.accounts[p.id]??0)===1?'':'s'} on it</p>
   <div class="flex gap-2"><Button size="sm" variant="outline" onclick={()=>edit(p)}><Pencil data-icon="inline-start"/>Edit</Button><Button size="sm" variant="ghost" disabled={busy} onclick={()=>removing=p}><Trash2 data-icon="inline-start"/>Delete</Button></div>
  </section>{/each}
 </div>
 {:else}<p class="label rounded-lg border px-2 py-10 text-center">{loading?'Loading…':'No plans yet. Make one, then give it to accounts or mark it the default.'}</p>{/if}
</div>

<Dialog.Root open={editing!==null} onOpenChange={o=>{if(!o)editing=null}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl">
 <Dialog.Header><Dialog.Title>{editing?'Edit plan':'New plan'}</Dialog.Title><Dialog.Description>What the accounts on it may use. Turning a feature off closes it for them at once, data kept.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={save}>
  <div class="grid gap-3 sm:grid-cols-2">
   <label class="field sm:col-span-2"><span class="label">Name</span><Input bind:value={form.name} required minlength={2} maxlength={60} placeholder="Basic, Pro, Trial…"/></label>
   <label class="field sm:col-span-2"><span class="label">Description (optional)</span><Textarea bind:value={form.about} rows={2} maxlength={300}/></label>
   <label class="field"><span class="label">Price (₹)</span><Input type="number" min={0} step="0.01" bind:value={form.rupees} required/></label>
   <label class="field"><span class="label">Runs for (days; 0: no end)</span><Input type="number" min={0} max={3660} bind:value={form.days} required/></label>
   <label class="field"><span class="label">Team members besides the owner (0: any)</span><Input type="number" min={0} max={1000} bind:value={form.maxUsers} required/></label>
   <label class="field"><span class="label">Companies (0: up to {list?.maxCompanies??5})</span><Input type="number" min={0} max={list?.maxCompanies??5} bind:value={form.maxCompanies} required/></label>
   <label class="field sm:col-span-2"><span class="label">Storage limit (MB; 0: 200 MB default, -1: unlimited)</span><Input type="number" min={-1} max={1048576} bind:value={form.storageMb} required/></label>
  </div>
  <fieldset class="grid gap-3"><legend class="label mb-1 font-medium uppercase">Features</legend>
   {#each groups as g (g.name)}<div class="grid gap-1.5 rounded-lg border p-3">
    <div class="flex items-center justify-between gap-2"><span class="font-medium">{g.name}</span><span class="flex gap-1"><Button type="button" size="xs" variant="ghost" onclick={()=>tickAll(g.features.map(f=>f.key),true)}>All</Button><Button type="button" size="xs" variant="ghost" onclick={()=>tickAll(g.features.map(f=>f.key),false)}>None</Button></span></div>
    <div class="grid gap-1.5 sm:grid-cols-2">{#each g.features as f (f.key)}<label class="flex items-start gap-2"><Checkbox class="mt-0.5 shrink-0" checked={has(f.key)} onCheckedChange={v=>tick(f.key,!!v)}/><span><span class="block text-sm font-medium">{f.label}</span><span class="label block">{f.about}</span></span></label>{/each}</div>
   </div>{/each}
  </fieldset>
  <div class="grid gap-2">
   <label class="flex items-center gap-2"><Checkbox bind:checked={form.active} onCheckedChange={v=>{if(!v)form.default=false}}/><span>On: it can be given (off keeps it on the accounts that have it)</span></label>
   <label class="flex items-center gap-2"><Checkbox bind:checked={form.default} onCheckedChange={v=>{if(v)form.active=true}}/><span>Default: accounts without a live subscription are on it</span></label>
  </div>
  <div class="flex justify-end gap-2"><Button type="button" variant="outline" onclick={()=>editing=null}>Cancel</Button><Button type="submit" disabled={busy||form.name.trim().length<2}>{busy?'Saving…':'Save plan'}</Button></div>
 </form>
</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!removing} onOpenChange={o=>{if(!o)removing=null}}><Dialog.Content class="sm:max-w-md">{#if removing}{@const p=removing}
 <Dialog.Header><Dialog.Title>Delete {p.name}?</Dialog.Title><Dialog.Description>Only a plan no live subscription is on can go. Accounts whose subscription on it ended move to the default plan.</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="outline" onclick={()=>removing=null}>Keep it</Button><Button variant="destructive" disabled={busy} onclick={()=>remove(p)}>Delete plan</Button></div>
{/if}</Dialog.Content></Dialog.Root>
