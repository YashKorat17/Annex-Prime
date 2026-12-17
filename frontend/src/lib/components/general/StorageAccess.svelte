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
 import { levels, type AccessLevel, type StorageItem } from '$lib/storage';
 import { dateLabel, roleLabel, type User } from '$lib/types';
 // Who sees and takes one file or folder, said by the owner: private keeps it from everybody not named here, and a name decides what
 // that person may do with it, whatever their role opens. Files inside a folder follow it unless they say otherwise themselves.
 let {item,onclose,onsaved}:{item:StorageItem;onclose:()=>void;onsaved:()=>void}=$props();
 type Row={user:string;level:AccessLevel;used?:string;again?:boolean};
 // svelte-ignore state_referenced_locally
 let hidden=$state(!!item.private);
 // svelte-ignore state_referenced_locally
 let people=$state<Row[]>((item.access??[]).map(g=>({user:g.user,level:g.level,used:g.used})));
 let team=$state<User[]>([]);let loading=$state(true);let busy=$state(false);
 onMount(async()=>{try{team=(await api<Reply<User[]>>('/team?limit=200')).data.filter(u=>u.role!=='owner'&&u.active)}catch(e){toast.error((e as Error).message)}finally{loading=false}});
 const name=(id:string)=>team.find(u=>u.id===id)?.name??(loading?'…':'Someone no longer in the team');
 let rest=$derived(team.filter(u=>!people.some(p=>p.user===u.id)));
 let offered=$derived(item.type==='folder'?levels.filter(l=>l[0]!=='once'):levels);
 async function save(){busy=true;
  try{const r=await api<Reply>(`/storage/${item.id}/access`,'PUT',{private:hidden,people:people.filter(p=>loading||team.some(u=>u.id===p.user)).map(p=>({user:p.user,level:p.level,again:!!p.again}))});
   toast.success(r.message);onsaved();onclose()}catch(e){toast.error((e as Error).message)}finally{busy=false}}
</script>

<Dialog.Root bind:open={()=>true,v=>{if(!v)onclose()}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg"><Dialog.Header><Dialog.Title class="break-words">Who can see {item.name}</Dialog.Title><Dialog.Description>People see files by their role (Team → Roles). Here you decide for this {item.type==='folder'?'folder and what is in it':'file'} alone.</Dialog.Description></Dialog.Header>
 <div class="grid gap-4">
  <SettingToggle bind:checked={hidden} hint="Only you, the owner, and the people named below see it.">Private</SettingToggle>
  <div class="grid gap-2"><span class="label">People</span>
   {#each people as p,i (p.user)}<div class="flex flex-wrap items-center gap-2 rounded-md border p-2"><span class="min-w-0 flex-1 basis-32 truncate font-medium" translate="no">{name(p.user)}</span>
    {#if p.used&&p.level==='once'&&!p.again}<Badge variant="outline">Taken {dateLabel(p.used)}</Badge><Button size="sm" variant="ghost" onclick={()=>p.again=true}><RotateCcw data-icon="inline-start"/>Give again</Button>{/if}
    <NativeSelect class="w-44" aria-label={`What ${name(p.user)} may do`} bind:value={p.level}>{#each offered as [v,t] (v)}<option value={v}>{t}</option>{/each}</NativeSelect>
    <Button size="icon-sm" variant="ghost" aria-label={`Remove ${name(p.user)}`} onclick={()=>people.splice(i,1)}><X/></Button></div>
   {:else}<p class="label rounded-md border border-dashed px-3 py-4 text-center">{hidden?'Nobody else sees it.':'Nobody is named: everyone sees it as their role allows.'}</p>{/each}
   {#if rest.length}<NativeSelect aria-label="Add a person" value="" onchange={e=>{const el=e.currentTarget as HTMLSelectElement;if(el.value)people.push({user:el.value,level:'load'});el.value=''}}><option value="">Add a person…</option>{#each rest as u (u.id)}<option value={u.id}>{u.name} · {roleLabel(u.role)}</option>{/each}</NativeSelect>
   {:else if !loading&&!team.length}<p class="label">Add people under Team first.</p>{/if}
  </div>
  <div class="flex justify-end gap-2"><Button variant="outline" onclick={onclose}>Cancel</Button><Button disabled={busy||loading} onclick={save}>Save access</Button></div>
 </div></Dialog.Content></Dialog.Root>
