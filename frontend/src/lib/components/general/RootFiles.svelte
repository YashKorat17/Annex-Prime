<script lang="ts">
 import { untrack } from 'svelte';
 import { ChevronLeft, ChevronRight, Lock, Search, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Textarea } from '$lib/components/ui/textarea';
 import { rootDeleteFiles, rootFiles, type RootFile } from '$lib/root';
 import { bytes, whenLabel } from '$lib/types';
 // The files one company keeps in Storage and the CAD Designer, for root: their names, folders and sizes (never what is in them), and
 // deleting those that must go, whoever put them there. It is for good; the company reads which files went and why.
 let {company,failed}:{company:{id:string;name:string};failed:(e:unknown)=>void}=$props();
 const size=50;
 let q=$state('');let sort=$state<'size'|'new'>('size');let page=$state(1);
 let rows=$state<RootFile[]>([]);let total=$state(0);let used=$state(0);let loading=$state(true);let busy=$state(false);
 // Picked files stay picked over pages and searches, so several go at once.
 let picked=$state<RootFile[]>([]);let asking=$state(false);let why=$state('');
 let pages=$derived(Math.max(1,Math.ceil(total/size)));let pickedBytes=$derived(picked.reduce((n,f)=>n+f.size,0));
 const has=(f:RootFile)=>picked.some(x=>x.id===f.id);
 const flip=(f:RootFile)=>picked=has(f)?picked.filter(x=>x.id!==f.id):[...picked,f];
 let all=$derived(rows.length>0&&rows.every(has));
 let asked=0;
 async function load(){const n=++asked;loading=true;try{const r=await rootFiles(company.id,q.trim(),sort,page,size);if(n===asked){rows=r.data;total=r.total??0;used=r.usedBytes}}catch(e){if(n===asked){rows=[];total=0;failed(e)}}finally{if(n===asked)loading=false}}
 $effect(()=>{void company.id;untrack(()=>{q='';page=1;picked=[];void load()})});
 let timer:ReturnType<typeof setTimeout>|undefined;
 function search(){clearTimeout(timer);timer=setTimeout(()=>{page=1;void load()},300)}
 async function remove(e:SubmitEvent){e.preventDefault();busy=true;try{toast.success((await rootDeleteFiles(company.id,picked.map(f=>f.id),why.trim())).message);asking=false;picked=[];why='';page=1;await load()}catch(err){failed(err)}finally{busy=false}}
</script>

<div class="grid gap-3">
 <div class="flex flex-wrap items-center gap-2">
  <label class="relative min-w-0 flex-1 basis-56"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><span class="sr-only">Search files</span><Input class="pl-8" bind:value={q} oninput={search} placeholder="File name, or who uploaded it"/></label>
  <NativeSelect class="w-40" aria-label="Order" bind:value={sort} onchange={()=>{page=1;void load()}}><option value="size">Largest first</option><option value="new">Newest first</option></NativeSelect>
  <Button variant="destructive" disabled={!picked.length||picked.length>200} onclick={()=>{why='';asking=true}}><Trash2 data-icon="inline-start"/>Delete{picked.length?` ${picked.length} · ${bytes(pickedBytes)}`:''}</Button>
 </div>
 <p class="label">{loading?'Loading…':`${total.toLocaleString('en-IN')} ${total===1?'file':'files'} · ${bytes(used)} used`}</p>
 <div class="overflow-hidden rounded-xl border">
  {#if rows.length}<label class="flex items-center gap-3 border-b bg-muted/60 px-3 py-2 text-sm font-medium"><Checkbox checked={all} onCheckedChange={()=>picked=all?picked.filter(f=>!rows.some(r=>r.id===f.id)):[...picked,...rows.filter(f=>!has(f))]}/>All on this page</label>{/if}
  <ul class="divide-y">{#each rows as f (f.id)}<li><label class="flex cursor-pointer items-center gap-3 px-3 py-2 hover:bg-muted/40"><Checkbox checked={has(f)} onCheckedChange={()=>flip(f)} aria-label={`Pick ${f.name}`}/>
   <span class="min-w-0 flex-1"><span class="flex min-w-0 items-center gap-1.5"><span class="truncate font-medium" translate="no" title={f.name}>{f.name}</span>{#if f.private}<Badge variant="outline"><Lock/>Private</Badge>{/if}</span><span class="label block truncate" translate="no">{[f.folder,f.by,whenLabel(f.createdAt)].filter(Boolean).join(' · ')}</span></span>
   <span class="shrink-0 tabular-nums">{bytes(f.size)}</span></label></li>
  {:else}<li class="label px-3 py-10 text-center">{loading?'Loading…':q.trim()?'No file matches.':'This company keeps no files.'}</li>{/each}</ul>
 </div>
 {#if pages>1}<div class="flex items-center justify-end gap-2"><span class="label text-sm">Page {page} of {pages}</span><Button variant="outline" size="icon" aria-label="Page before" disabled={page<=1||loading} onclick={()=>{page--;void load()}}><ChevronLeft/></Button><Button variant="outline" size="icon" aria-label="Next page" disabled={page>=pages||loading} onclick={()=>{page++;void load()}}><ChevronRight/></Button></div>{/if}
</div>

<Dialog.Root bind:open={asking}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Delete {picked.length} {picked.length===1?'file':'files'} of <span translate="no">{company.name}</span>?</Dialog.Title><Dialog.Description>{bytes(pickedBytes)} leave the server for good, and nobody can bring them back from here. The company gets a notification with the names and your reason.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={remove}><ul class="label max-h-32 overflow-y-auto rounded-md border px-3 py-2">{#each picked as f (f.id)}<li class="truncate" translate="no">{f.name}</li>{/each}</ul>
  <label class="field"><span class="label">Why (they read this)</span><Textarea bind:value={why} rows={2} required minlength={3} maxlength={200} placeholder="Not for business use, over the storage limit…"/></label>
  <div class="flex justify-end gap-2"><Button type="button" variant="outline" onclick={()=>asking=false}>Cancel</Button><Button type="submit" variant="destructive" disabled={busy||why.trim().length<3}>{busy?'Deleting…':'Delete for good'}</Button></div></form></Dialog.Content></Dialog.Root>
