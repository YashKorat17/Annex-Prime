<script lang="ts">
 import { untrack } from 'svelte';
 import { FilePlus2, FileBox, Folder, FolderUp, Upload, X } from '@lucide/svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import CadCategoryPicker from './CadCategoryPicker.svelte';
 import FolderPicker from './FolderPicker.svelte';
 import WhoSees from './WhoSees.svelte';
 import { chosen, droparea, type Dropped } from '$lib/dropfiles';
 import type { Counted } from '$lib/storage';
 import { bytes } from '$lib/types';
 import type { UploadPlan } from '$lib/uploads.svelte';
 // The upload window of Storage and the CAD Designer (cad): files and whole folders, dropped or chosen, the folder they go in, and whether
 // they are private or public. It only asks; the page sends them (Uploads.carry), so it can be left while they go up.
 let {files:start=[],folder:at='',home='',homeClosed=false,cad=false,boss=false,categories=[],category='',onclose,onsend}:{files?:Dropped[];folder?:string;home?:string;homeClosed?:boolean;cad?:boolean;boss?:boolean;categories?:Counted[];category?:string;onclose:()=>void;onsend:(plan:UploadPlan)=>void}=$props();
 let files=$state.raw<Dropped[]>(untrack(()=>start));let folder=$state(untrack(()=>at||home));let closed=$state(false);let hide=$state(false);let into=$state(untrack(()=>category));
 let over=$state(false);let pickFiles=$state<HTMLInputElement|null>(null);let pickFolder=$state<HTMLInputElement|null>(null);
 // A folder shows as one line, with how many files are in it.
 let lines=$derived.by(()=>{const m=new Map<string,{name:string;folder:boolean;count:number;size:number}>();
  for(const f of files){const top=f.path.split('/')[0],key=top?`folder ${top}`:`file ${f.file.name} ${f.file.size} ${f.file.lastModified}`,l=m.get(key)??{name:top||f.file.name,folder:!!top,count:0,size:0};l.count++;l.size+=f.file.size;m.set(key,l)}
  return [...m].map(([key,l])=>({key,...l}))});
 let total=$derived(files.reduce((n,f)=>n+f.file.size,0));
 // The same file chosen twice goes up once.
 const same=(a:Dropped,b:Dropped)=>a.path===b.path&&a.file.name===b.file.name&&a.file.size===b.file.size&&a.file.lastModified===b.file.lastModified;
 function add(more:Dropped[]){files=[...files,...more.filter(m=>!files.some(f=>same(f,m)))]}
 function drop(l:{name:string;folder:boolean;key:string}){files=files.filter(f=>l.folder?f.path.split('/')[0]!==l.name:!!f.path||`file ${f.file.name} ${f.file.size} ${f.file.lastModified}`!==l.key)}
 function picked(e:Event&{currentTarget:HTMLInputElement}){const input=e.currentTarget;add(chosen(input.files));input.value=''}
</script>

<Dialog.Root bind:open={()=>true,v=>{if(!v)onclose()}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-xl"><Dialog.Header><Dialog.Title>Upload files</Dialog.Title><Dialog.Description>{cad?'CAD files, pictures or any other, up to 2 GB each. A 3D file gets its pictures by itself.':'Any files, up to 2 GB each.'}</Dialog.Description></Dialog.Header>
 <div class="grid gap-4">
  <div {@attach droparea(add,on=>over=on)} class={['grid justify-items-center gap-3 rounded-2xl border-2 border-dashed px-4 py-7 text-center',over&&'border-foreground bg-muted']}>
   <Upload class="text-muted-foreground size-7"/><p class="font-medium">Drop files or folders here</p>
   <div class="flex flex-wrap justify-center gap-2"><Button type="button" size="sm" variant="outline" onclick={()=>pickFiles?.click()}><FilePlus2 data-icon="inline-start"/>Choose files</Button><Button type="button" size="sm" variant="outline" class="pointer-coarse:hidden" onclick={()=>pickFolder?.click()}><FolderUp data-icon="inline-start"/>Choose a folder</Button></div>
   <input bind:this={pickFiles} type="file" multiple class="hidden" aria-hidden="true" tabindex="-1" onchange={picked}/><input bind:this={pickFolder} type="file" webkitdirectory class="hidden" aria-hidden="true" tabindex="-1" onchange={picked}/>
  </div>
  {#if files.length}<div class="grid gap-1"><p class="label">{files.length} {files.length===1?'file':'files'} · {bytes(total)}</p>
   <ul class="grid max-h-48 gap-1 overflow-y-auto">{#each lines.slice(0,200) as l (l.key)}<li class="flex min-w-0 items-center gap-2 rounded-md border py-1 pr-1 pl-2.5 text-sm">{#if l.folder}<Folder class="size-4 shrink-0"/>{:else}<FileBox class="text-muted-foreground size-4 shrink-0"/>{/if}<span class="min-w-0 flex-1 truncate" translate="no">{l.name}</span><span class="label shrink-0 text-xs tabular-nums">{l.folder?`${l.count} · `:''}{bytes(l.size)}</span><Button type="button" size="icon-sm" variant="ghost" aria-label={`Leave out ${l.name}`} onclick={()=>drop(l)}><X/></Button></li>{/each}</ul>{#if lines.length>200}<p class="label text-xs">and {lines.length-200} more</p>{/if}</div>{/if}
  <div class={['grid gap-4',cad&&categories.length&&'sm:grid-cols-2']}><FolderPicker {cad} {home} {homeClosed} bind:value={folder} bind:closed/>
   {#if cad&&categories.length}<div class="grid content-start gap-1.5"><span class="label">Category (optional)</span><CadCategoryPicker {categories} bind:value={into}/></div>{/if}</div>
  <WhoSees bind:hide {closed} {boss}/>
  <div class="flex justify-end gap-2"><Button type="button" variant="outline" onclick={onclose}>Cancel</Button><Button type="button" disabled={!files.length||(cad&&!folder)} onclick={()=>onsend({files,folder,closed,hide,category:cad?into:undefined})}><Upload data-icon="inline-start"/>Upload{files.length?` ${files.length} ${files.length===1?'file':'files'}`:''}</Button></div>
 </div></Dialog.Content></Dialog.Root>
