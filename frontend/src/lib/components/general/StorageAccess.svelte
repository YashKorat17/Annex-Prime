<script lang="ts">
 import { onMount } from 'svelte';
 import { RotateCcw, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import SettingToggle from './SettingToggle.svelte';
 import { api, type Reply } from '$lib/api';
 import { ended, levels, spans, type AccessLevel, type StorageItem } from '$lib/storage';
 import { dateLabel, roleLabel, whenLabel, type User } from '$lib/types';
 // Who sees and takes one file or folder, said by the owner: besides them only the people named on it, or on a folder holding it, and the
 // name says what they may do there. Private takes the folders above out of it: who is named here alone counts. Files inside a folder
 // follow it unless they say otherwise themselves. What a person is given may end by itself: from then on the item is closed to them.
 let {item,onclose,onsaved}:{item:StorageItem;onclose:()=>void;onsaved:()=>void}=$props();
 // span: how long from saving on, in minutes ('0' no end), or 'kept' for the end it has already.
 type Row={user:string;level:AccessLevel;used?:string;again?:boolean;until?:string;span:string};
 // svelte-ignore state_referenced_locally
 let hidden=$state(!!item.private);
 // svelte-ignore state_referenced_locally
 let people=$state<Row[]>((item.access??[]).map(g=>({user:g.user,level:g.level,used:g.used,until:g.until,span:g.until?'kept':'0'})));
 // team is everyone who still has an account here; only those who can sign in (active) are offered. Somebody put on hold keeps
 // the access they were given, and so does everyone when the team did not load: nothing is saved then.
 let team=$state<User[]>([]);let loading=$state(true);let failed=$state(false);let busy=$state(false);
 onMount(async()=>{try{team=(await api<Reply<User[]>>('/team?limit=200')).data.filter(u=>u.role!=='owner')}catch(e){failed=true;toast.error((e as Error).message)}finally{loading=false}});
 const name=(id:string)=>team.find(u=>u.id===id)?.name??(loading?'…':failed?'Someone in the team':'Someone no longer in the team');
 let rest=$derived(team.filter(u=>u.active&&!people.some(p=>p.user===u.id)));
 let offered=$derived(item.type==='folder'?levels.filter(l=>l[0]!=='once'):levels);
 async function save(){busy=true;
  try{const r=await api<Reply>(`/storage/${item.id}/access`,'PUT',{private:hidden,people:people.filter(p=>team.some(u=>u.id===p.user)).map(p=>({user:p.user,level:p.level,again:!!p.again,...(p.span==='kept'?{until:p.until}:{minutes:Number(p.span)||undefined})}))});
   toast.success(r.message);onsaved();onclose()}catch(e){toast.error((e as Error).message)}finally{busy=false}}
</script>

<Dialog.Root bind:open={()=>true,v=>{if(!v)onclose()}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg"><Dialog.Header><Dialog.Title class="break-words">Who can see <span translate="no">{item.name}</span></Dialog.Title><Dialog.Description>{item.type==='folder'?'Your team sees this folder, and what is in it, only if you name them here or on a folder above it.':'Your team sees this file only if you name them here or on its folder.'}</Dialog.Description></Dialog.Header>
 <div class="grid gap-4">
  <SettingToggle bind:checked={hidden} hint="Only you and the people named below see it, whoever has the folder above. Links to it stop working.">Private</SettingToggle>
  <div class="grid gap-2"><span class="label">People</span>
   {#each people as p,i (p.user)}<div class="flex flex-wrap items-center gap-2 rounded-md border p-2"><span class="min-w-0 flex-1 basis-32 truncate font-medium" translate="no">{name(p.user)}</span>
    {#if p.used&&p.level==='once'&&!p.again}<Badge variant="outline">Taken {dateLabel(p.used)}</Badge><Button size="sm" variant="ghost" onclick={()=>p.again=true}><RotateCcw data-icon="inline-start"/>Give again</Button>{/if}
    <NativeSelect class="w-44" aria-label={`What ${name(p.user)} may do`} bind:value={p.level}>{#each offered as [v,t] (v)}<option value={v}>{t}</option>{/each}</NativeSelect>
    <NativeSelect class="w-44" aria-label={`How long ${name(p.user)} has it`} bind:value={p.span}>{#if p.until}<option value="kept">{ended(p.until)?'Ended':'Until'} {whenLabel(p.until)}</option>{/if}{#each spans as [n,t] (n)}<option value={String(n)}>{n?`For ${t}`:t}</option>{/each}</NativeSelect>
    <Button size="icon-sm" variant="ghost" aria-label={`Remove ${name(p.user)}`} onclick={()=>people.splice(i,1)}><X/></Button></div>
   {:else}<p class="label rounded-md border border-dashed px-3 py-4 text-center">{hidden?'Nobody else sees it.':item.parentId?'Nobody is named here: whoever was given its folder sees it.':'Nobody is named: only you see it.'}</p>{/each}
   {#if rest.length}<NativeSelect aria-label="Add a person" value="" onchange={e=>{const el=e.currentTarget as HTMLSelectElement;if(el.value)people.push({user:el.value,level:'load',span:'0'});el.value=''}}><option value="">Add a person…</option>{#each rest as u (u.id)}<option value={u.id}>{u.name} · {roleLabel(u.role)}</option>{/each}</NativeSelect>
   {:else if failed}<p class="label">The team did not load, so nothing can be saved here. Close this and open it again.</p>
   {:else if !loading&&!team.length}<p class="label">Add people under Team first.</p>{/if}
  </div>
  {#if people.some(p=>p.span!=='0')}<p class="label">Once the time is over, this {item.type==='folder'?'folder':'file'} closes to that person, even if they have the folder above it.</p>{/if}
  <div class="flex justify-end gap-2"><Button variant="outline" onclick={onclose}>Cancel</Button><Button disabled={busy||loading||failed} onclick={save}>Save access</Button></div>
 </div></Dialog.Content></Dialog.Root>
