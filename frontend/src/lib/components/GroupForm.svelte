<script lang="ts">
 import { Search } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import { grams, stockTotal, type BulkEdit, type ERPRecord, type Kind } from '$lib/types';
 import { title, titleWords } from '$lib/validate';
 // A product group or a rack group. rows: every product or rack. group: the group being edited, '' for a new one. ids: those ticked when the form opens.
 let {open=$bindable(),kind,group,ids:picked,rows,save}: {open:boolean;kind:Kind;group:string;ids:string[];rows:ERPRecord[];save:(edit:BulkEdit)=>Promise<{message:string}>}=$props();
 const first=(()=>({group,ids:picked}))();
 let name=$state(first.group);let ids=$state(first.ids);let query=$state('');let busy=$state(false);let error=$state('');
 let isRack=$derived(kind==='racks');let word=$derived(isRack?'rack':'product');
 let names=$derived([...new Set(rows.map(x=>x.group).filter(Boolean))].sort());
 // Rows ticked at the start come first and stay put while ticking.
 const order=(()=>[...rows].sort((a,b)=>Number(first.ids.includes(b.id))-Number(first.ids.includes(a.id))||a.name.localeCompare(b.name)))();
 let listed=$derived(order.filter(x=>`${x.name} ${x.code} ${x.group}`.toLowerCase().includes(query.trim().toLowerCase())));
 const edit=(ids:string[],group:string):BulkEdit=>({ids,stockGroups:[],group});
 async function run(message:string,edits:BulkEdit[]){error='';busy=true;try{for(const x of edits)await save(x);toast.success(message);open=false}catch(err){error=(err as Error).message}finally{busy=false}}
 function apply(e:SubmitEvent){
  e.preventDefault();error='';const to=titleWords(name);
  if(to.length<2||!ids.length){error=`Enter a group name and tick at least one ${word}.`;return}
  // Unticking a member of the group being edited takes it out of the group.
  const left=first.group?first.ids.filter(id=>!ids.includes(id)):[];
  void run(`${to}: ${ids.length} ${word}${ids.length===1?'':'s'}`,[...(left.length?[edit(left,'')]:[]),edit(ids,to)]);
 }
</script>
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg"><Dialog.Header><Dialog.Title>{first.group?`Edit ${first.group}`:isRack?'Rack group':'Product group'}</Dialog.Title><Dialog.Description>{first.group?`Rename it, or tick and untick its ${word}s.`:`Type a new name such as ${isRack?'Front Counter':'Chain'}, or pick a group, then tick its ${word}s.`}</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={apply}>
  <label class="field"><span class="label">Group name</span><Input required minlength={2} maxlength={80} list="group-names" placeholder={isRack?'e.g. Front Counter':'e.g. Chain'} bind:value={name} oninput={title}/></label>
  <datalist id="group-names">{#each names as n}<option value={n}></option>{/each}</datalist>
  <section class="grid gap-2">
   <div class="relative"><Search class="text-muted-foreground absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" aria-label={`Search ${word}s`} placeholder="Search name or code…" bind:value={query} onkeydown={e=>{if(e.key==='Enter')e.preventDefault()}}/></div>
   <ul class="max-h-64 overflow-y-auto rounded-md border">{#each listed as x (x.id)}<li><label class="flex items-center gap-2 border-b px-3 py-2 hover:bg-muted"><input type="checkbox" bind:group={ids} value={x.id}/><span class="min-w-0 flex-1"><span class="block truncate font-medium">{x.name}</span><span class="label">{x.code}{x.group?` · ${x.group}`:''}</span></span><span class="num text-xs">{grams(isRack?x.weightMg:stockTotal(x))}</span></label></li>{:else}<li class="label px-3 py-2">No {word}s found.</li>{/each}</ul>
   <span class="label">{ids.length} {word}{ids.length===1?'':'s'} ticked</span>
  </section>
  {#if error}<p class="text-destructive">{error}</p>{/if}
  <div class="flex flex-wrap justify-end gap-2">{#if first.group}<Button type="button" variant="outline" class="mr-auto" disabled={busy} onclick={()=>run(`Group ${first.group} deleted; its ${word}s stay`,[edit(first.ids,'')])}>Delete group</Button>{/if}<Button type="button" variant="ghost" onclick={()=>open=false}>Cancel</Button><Button type="submit" disabled={busy}>{busy?'Saving…':'Save group'}</Button></div>
 </form>
</Dialog.Content></Dialog.Root>
