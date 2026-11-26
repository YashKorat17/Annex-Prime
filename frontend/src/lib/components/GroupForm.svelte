<script lang="ts">
 import { Search } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as Dialog from '$lib/components/ui/dialog';
 import { grams, groupJoin, groupLevels, groupParent, groupPaths, inGroup, stockTotal, type BulkEdit, type ERPRecord, type Kind } from '$lib/types';
 import { groupPath, title, titleWords } from '$lib/validate';
 // A product group or a rack group. rows: every product or rack. group: the group being edited, '' for a new one.
 // parent: a new group's place inside another (racks). ids: those ticked when the form opens.
 let {open=$bindable(),kind,group,parent='',ids:picked,rows,save}: {open:boolean;kind:Kind;group:string;parent?:string;ids:string[];rows:ERPRecord[];save:(edit:BulkEdit)=>Promise<{message:string}>}=$props();
 const first=(()=>({group,ids:picked,parent:group?groupParent(group):parent}))();
 let name=$state(groupLevels(first.group).at(-1)??'');let inside=$state(first.parent);let ids=$state(first.ids);let query=$state('');let busy=$state(false);let error=$state('');
 let isRack=$derived(kind==='racks');let word=$derived(isRack?'rack':'product');
 let names=$derived(groupPaths(rows.map(x=>x.group)));
 // A group cannot go inside itself or a group inside it.
 let places=$derived(names.filter(p=>!first.group||!inGroup(p,first.group)));
 // Rows ticked at the start come first and stay put while ticking.
 const order=(()=>[...rows].sort((a,b)=>Number(first.ids.includes(b.id))-Number(first.ids.includes(a.id))||a.name.localeCompare(b.name)))();
 // Inside a group only what that group holds is listed, and a ticked row stays listed so no tick is hidden.
 const offered=(x:ERPRecord)=>!inside||inGroup(x.group,inside)||first.ids.includes(x.id)||ids.includes(x.id);
 let listed=$derived(order.filter(x=>offered(x)&&`${x.name} ${x.code} ${x.group}`.toLowerCase().includes(query.trim().toLowerCase())));
 const edit=(ids:string[],group:string):BulkEdit=>({ids,group});
 // Moves the groups inside this one along with it, each keeping its own place under the new path. skip: rows going elsewhere.
 const moved=(to:string,skip:string[]=[])=>groupPaths(rows.map(x=>x.group)).filter(p=>first.group&&p!==first.group&&inGroup(p,first.group)&&rows.some(x=>x.group===p)).map(p=>edit(rows.filter(x=>x.group===p&&!skip.includes(x.id)).map(x=>x.id),groupJoin([...groupLevels(to),...groupLevels(p).slice(groupLevels(first.group).length)])));
 async function run(message:string,edits:BulkEdit[]){error='';busy=true;try{for(const x of edits)if(x.ids.length)await save(x);toast.success(message);open=false}catch(err){error=(err as Error).message}finally{busy=false}}
 function apply(e:SubmitEvent){
  e.preventDefault();error='';const to=groupPath(groupJoin([...groupLevels(inside),titleWords(name)]));
  if(titleWords(name).length<2||(!ids.length&&!moved(to).length)){error=`Enter a group name and tick at least one ${word}.`;return}
  // Unticking a member of the group being edited hands it to the group around it, as deleting does. A row ticked out of an inner group leaves that group.
  const left=first.group?first.ids.filter(id=>!ids.includes(id)):[];
  const inner=moved(to,ids),count=ids.length+inner.reduce((s,x)=>s+x.ids.length,0);
  void run(`${to}: ${count} ${word}${count===1?'':'s'}`,[edit(left,first.parent),edit(ids,to),...inner]);
 }
 // Deleting a group hands what it holds, and the groups inside it, to the group around it.
 const remove=()=>run(`Group ${first.group} deleted; its ${word}s stay`,[edit(first.ids,first.parent),...moved(first.parent)]);
</script>
<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg"><Dialog.Header><Dialog.Title>{first.group?`Edit ${first.group}`:isRack?'Rack group':'Product group'}</Dialog.Title><Dialog.Description>{first.group?`Rename it, move it, or tick and untick its ${word}s.`:`Type a new name such as ${isRack?'Front Counter':'Chain'}, or pick a group, then tick its ${word}s.`}</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={apply}>
  <div class={['grid gap-3',isRack&&'sm:grid-cols-2']}>
   {#if isRack}<label class="field"><span class="label">Inside group</span><NativeSelect class="w-full" bind:value={inside}><option value="">None: a main group</option>{#each places as p}<option value={p}>{p}</option>{/each}</NativeSelect></label>{/if}
   <label class="field"><span class="label">Group name</span><Input required minlength={2} maxlength={80} list="group-names" placeholder={isRack?'e.g. Front Counter':'e.g. Chain'} bind:value={name} oninput={title}/></label>
  </div>
  <datalist id="group-names">{#each names.filter(n=>groupParent(n)===inside) as n}<option value={groupLevels(n).at(-1)}></option>{/each}</datalist>
  <section class="grid gap-2">
   <div class="relative"><Search class="text-muted-foreground absolute top-2.5 left-2.5 size-4"/><Input class="pl-8" aria-label={`Search ${word}s`} placeholder="Search name or code…" bind:value={query} onkeydown={e=>{if(e.key==='Enter')e.preventDefault()}}/></div>
   <ul class="max-h-64 overflow-y-auto rounded-md border">{#each listed as x (x.id)}<li><label class="flex items-center gap-2 border-b px-3 py-2 hover:bg-muted"><Checkbox checked={ids.includes(x.id)} onCheckedChange={v=>ids=v?[...ids,x.id]:ids.filter(id=>id!==x.id)}/><span class="min-w-0 flex-1"><span class="block truncate font-medium">{x.name}</span><span class="label">{x.code}{x.group?` · ${x.group}`:''}</span></span><span class="num text-xs">{grams(isRack?x.weightMg:stockTotal(x))}</span></label></li>{:else}<li class="label px-3 py-2">No {word}s found.</li>{/each}</ul>
   <span class="label">{ids.length} {word}{ids.length===1?'':'s'} ticked{inside?` · showing ${inside} only`:''}</span>
  </section>
  {#if error}<p class="text-destructive">{error}</p>{/if}
  <div class="flex flex-wrap justify-end gap-2">{#if first.group}<Button type="button" variant="outline" class="mr-auto" disabled={busy} onclick={remove}>Delete group</Button>{/if}<Button type="button" variant="ghost" onclick={()=>open=false}>Cancel</Button><Button type="submit" disabled={busy}>{busy?'Saving…':'Save group'}</Button></div>
 </form>
</Dialog.Content></Dialog.Root>
