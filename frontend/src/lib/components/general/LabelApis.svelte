<script lang="ts">
 import { untrack } from 'svelte';
 import { Braces, Copy, Pencil, Play, Plus, Trash2, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { api, type Reply } from '$lib/api';
 import { dateLabel, uid } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Label APIs (/apis): data the company puts together for its own labels and layouts. An API stands on one module (invoices) and
 // answers a record of it as the fields chosen here, the record's own and those it relates to (the invoice's customer). In AnnexOne
 // Desktop each is a type of layout: the designer offers its fields, and printing a layout reads it for the record printed.
 let {store,writable}:{store:WorkspaceStore;writable:boolean}=$props();
 interface Variable { key: string; label: string; kind: string; group: string; items?: { key: string; label: string }[] }
 interface Module { kind: string; label: string; variables: Variable[] }
 interface Field { key: string; label: string; from: string }
 interface LabelApi { id: string; name: string; slug: string; about?: string; kind: string; fields: Field[]; by: string; updatedAt: string }
 interface Found { id: string; code: string; name: string; sub: string }
 let rows=$state<LabelApi[]>([]);let modules=$state<Module[]>([]);let loading=$state(true);let failed=$state('');let busy=$state(false);
 async function load(){failed='';try{const r=await api<Reply<LabelApi[]>&{modules:Module[]}>('/apis');rows=r.data;modules=r.modules}catch(e){failed=(e as Error).message}finally{loading=false}}
 $effect(()=>{void store.changes.apis;untrack(()=>void load())});
 const moduleName=(kind:string)=>modules.find(m=>m.kind===kind)?.label??kind;

 // ----- the form: rows carry an id of their own, so editing a field's name does not move the cursor -----
 type Row=Field&{n:string};
 let form=$state<{id:string;slug:string;name:string;about:string;kind:string;fields:Row[]}|null>(null);let deleting=$state<LabelApi|null>(null);
 let vars=$derived(modules.find(m=>m.kind===form?.kind)?.variables??[]);let groups=$derived([...new Set(vars.map(v=>v.group))]);
 const row=(f:Field):Row=>({...f,n:uid()});
 function start(a?:LabelApi){tested=null;found=[];record='';query='';form=a?{id:a.id,slug:a.slug,name:a.name,about:a.about??'',kind:a.kind,fields:a.fields.map(row)}:{id:'',slug:'',name:'',about:'',kind:modules.find(m=>m.kind==='invoices')?.kind??modules[0]?.kind??'',fields:[]}}
 // party.phone becomes partyPhone; a second one of the same name partyPhone2.
 function keyFor(from:string){const base=from.split('.').map((p,i)=>i?p[0]?.toUpperCase()+p.slice(1):p).join('').replace(/[^A-Za-z0-9_]/g,'')||'field';let k=base;for(let n=2;form?.fields.some(f=>f.key===k);n++)k=base+n;return k}
 function addValue(e:Event&{currentTarget:HTMLSelectElement}){const from=e.currentTarget.value;e.currentTarget.value='';const v=vars.find(x=>x.key===from);if(form&&v)form.fields.push(row({key:keyFor(from),label:v.label,from}))}
 function addText(){form?.fields.push(row({key:keyFor('text'),label:'',from:vars.some(v=>v.key==='party.name')?'{{party.name}}, {{party.city}}':'{{name}}'}))}
 const fieldsOf=()=>(form?.fields??[]).map(({key,label,from})=>({key,label,from}));
 async function save(e:SubmitEvent){e.preventDefault();const f=form;if(!f)return;busy=true;
  try{const r=await api<Reply<LabelApi>>(f.id?`/apis/${f.id}`:'/apis',f.id?'PATCH':'POST',{name:f.name,about:f.about,kind:f.kind,fields:fieldsOf()});toast.success(r.message);form=null;await load()}catch(err){toast.error((err as Error).message)}finally{busy=false}}
 async function remove(){const a=deleting;if(!a)return;busy=true;try{toast.success((await api(`/apis/${a.id}`,'DELETE')).message);deleting=null;await load()}catch(e){toast.error((e as Error).message)}finally{busy=false}}

 // ----- trying it on a record -----
 let query=$state('');let found=$state<Found[]>([]);let record=$state('');let tested=$state<Record<string,unknown>|null>(null);
 $effect(()=>{const kind=form?.kind,q=query;if(!kind)return;const t=setTimeout(()=>void api<Reply<Found[]>>(`/apis/records?kind=${kind}&q=${encodeURIComponent(q)}`).then(r=>{found=r.data;if(!found.some(x=>x.id===record))record=found[0]?.id??''}).catch(()=>{found=[]}),q?250:0);return()=>clearTimeout(t)});
 async function test(){if(!form||!record)return;busy=true;try{tested=(await api<Reply<Record<string,unknown>>>('/apis/test','POST',{kind:form.kind,fields:fieldsOf(),record})).data}catch(e){tested=null;toast.error((e as Error).message)}finally{busy=false}}
 const shown=(v:unknown)=>Array.isArray(v)?`${v.length} row${v.length===1?'':'s'}`:String(v??'')||'—';
 const address=(a:LabelApi)=>`/api/desktop/data/${a.kind}/{id}?type=api:${a.slug}`;
 const copy=(t:string)=>void navigator.clipboard.writeText(t).then(()=>toast.success('Copied')).catch(()=>toast.error('Could not copy'));
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-center justify-between gap-2"><p class="label max-w-2xl">Put together the data your labels print: a Delivery API on invoices, with the invoice’s number and its customer’s name, phone and address. AnnexOne Desktop offers each one as a layout type, and reads it when the label prints.</p>
  {#if writable&&modules.length}<Button onclick={()=>start()}><Plus data-icon="inline-start"/>New API</Button>{/if}</div>
 {#if failed}<div class="grid justify-items-center gap-2 rounded-2xl border py-10 text-center"><p>{failed}</p><Button size="sm" variant="outline" onclick={load}>Try again</Button></div>
 {:else if loading}<p class="label py-12 text-center">Loading…</p>
 {:else if !rows.length}<div class="grid justify-items-center gap-2 rounded-2xl border border-dashed px-4 py-14 text-center"><Braces class="text-muted-foreground size-8"/><p class="font-medium">No label APIs yet</p><p class="label">Make one here, then design a layout of its type in AnnexOne Desktop.</p></div>
 {:else}<div class="grid gap-3 md:grid-cols-2">{#each rows as a (a.id)}
  <article class="grid min-w-0 content-start gap-2 rounded-2xl border bg-white p-4">
   <div class="flex items-start justify-between gap-2"><div class="min-w-0"><p class="truncate font-medium" translate="no">{a.name}</p><p class="label">{moduleName(a.kind)} · {a.fields.length} field{a.fields.length===1?'':'s'} · {a.by}, {dateLabel(a.updatedAt)}</p></div>
    {#if writable}<div class="flex gap-1"><Button variant="ghost" size="icon-sm" aria-label={`Edit ${a.name}`} onclick={()=>start(a)}><Pencil/></Button><Button variant="ghost" size="icon-sm" aria-label={`Delete ${a.name}`} onclick={()=>deleting=a}><Trash2/></Button></div>{/if}</div>
   {#if a.about}<p class="text-sm">{a.about}</p>{/if}
   <div class="flex flex-wrap gap-1" translate="no">{#each a.fields.slice(0,12) as f (f.key)}<Badge variant="outline">{f.key}</Badge>{/each}{#if a.fields.length>12}<Badge variant="outline">+{a.fields.length-12}</Badge>{/if}</div>
   <div class="bg-muted/50 flex items-center gap-2 rounded-md px-2 py-1"><code class="min-w-0 flex-1 truncate text-xs" title={address(a)} translate="no">GET {address(a)}</code><Button variant="ghost" size="icon-sm" aria-label="Copy the address" onclick={()=>copy(address(a))}><Copy/></Button></div>
  </article>{/each}</div>{/if}
</div>

<Dialog.Root bind:open={()=>!!form,v=>{if(!v)form=null}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl"><Dialog.Header><Dialog.Title>{form?.id?'Edit label API':'New label API'}</Dialog.Title><Dialog.Description>A field takes one value of the record or of what it relates to, or a text with values in it: {'{{party.name}}, {{party.city}}'}</Dialog.Description></Dialog.Header>
 {#if form}{const f=$derived(form)}<form class="grid gap-4" onsubmit={save}>
  <div class="grid gap-4 sm:grid-cols-2"><label class="grid gap-1.5"><span class="label">Name</span><Input bind:value={f.name} required minlength={2} maxlength={60} placeholder="Delivery"/></label>
   <label class="grid gap-1.5"><span class="label">Stands on</span><NativeSelect class="w-full" bind:value={f.kind} disabled={!!f.fields.length} title={f.fields.length?'Remove the fields to choose another module':undefined}>{#each modules as m (m.kind)}<option value={m.kind}>{m.label}</option>{/each}</NativeSelect></label>
   <label class="grid gap-1.5 sm:col-span-2"><span class="label">What it is for (optional)</span><Input bind:value={f.about} maxlength={200}/></label></div>
  <fieldset class="grid gap-2"><legend class="label mb-1">Fields</legend>
   {#each f.fields as x,i (x.n)}<div class="grid grid-cols-[1fr_1fr_auto] gap-2 sm:grid-cols-[1fr_1fr_1.5fr_auto]"><Input aria-label="Field name" placeholder="customerPhone" required maxlength={40} pattern="[A-Za-z][A-Za-z0-9_]*" title="Letters, digits and _, starting with a letter" bind:value={x.key}/><Input aria-label="Label" placeholder="Label" maxlength={60} bind:value={x.label}/><Button type="button" variant="ghost" size="icon" class="sm:order-last" aria-label={`Remove ${x.key}`} onclick={()=>f.fields.splice(i,1)}><X/></Button><Input class="col-span-3 font-mono text-xs sm:col-span-1" aria-label="Where it comes from" required maxlength={400} list="api-values" bind:value={x.from}/></div>{/each}
   <datalist id="api-values">{#each vars as v (v.key)}<option value={v.key}>{v.group}: {v.label}</option>{/each}</datalist>
   <div class="flex flex-wrap gap-2"><NativeSelect class="w-full sm:w-72" aria-label="Add a value" onchange={addValue}><option value="">Add a value…</option>{#each groups as g (g)}<optgroup label={g}>{#each vars.filter(v=>v.group===g) as v (v.key)}<option value={v.key}>{v.label}{v.kind==='list'?' (rows)':''}</option>{/each}</optgroup>{/each}</NativeSelect><Button type="button" variant="outline" onclick={addText}><Plus data-icon="inline-start"/>Add a text</Button></div></fieldset>
  <section class="grid gap-2 rounded-2xl border p-3"><h3 class="font-medium">Try it</h3>
   <div class="grid gap-2 sm:grid-cols-[1fr_1.5fr_auto]"><Input type="search" placeholder={`Find in ${moduleName(f.kind).toLowerCase()}`} aria-label="Find a record" bind:value={query}/><NativeSelect class="w-full" aria-label="Record" bind:value={record}>{#each found as r (r.id)}<option value={r.id}>{[r.code,r.name,r.sub].filter(Boolean).join(' · ')}</option>{:else}<option value="">No records</option>{/each}</NativeSelect><Button type="button" variant="outline" disabled={busy||!record||!f.fields.length} onclick={test}><Play data-icon="inline-start"/>Run</Button></div>
   {#if tested}<dl class="grid gap-1 text-sm">{#each Object.entries(tested) as [k,v] (k)}<div class="flex gap-3 border-b py-1 last:border-0"><dt class="label w-40 shrink-0 truncate font-mono" translate="no">{k}</dt><dd class="min-w-0 break-words" translate="no">{shown(v)}</dd></div>{/each}</dl>{/if}</section>
  <Button type="submit" disabled={busy||!f.fields.length}>{f.id?'Save API':'Create API'}</Button>
 </form>{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={()=>!!deleting,v=>{if(!v)deleting=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Delete {deleting?.name}?</Dialog.Title><Dialog.Description>AnnexOne Desktop no longer offers it. An API a layout still prints cannot be deleted.</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="outline" onclick={()=>deleting=null}>Cancel</Button><Button variant="destructive" disabled={busy} onclick={remove}>Delete</Button></div></Dialog.Content></Dialog.Root>
