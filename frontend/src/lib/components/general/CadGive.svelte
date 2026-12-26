<script lang="ts">
 import { onMount } from 'svelte';
 import { Search, UserRoundCheck, UserRoundX } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Tabs from '$lib/components/ui/tabs';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import SettingToggle from './SettingToggle.svelte';
 import { api, type Reply } from '$lib/api';
 import { levels, spans, type AccessLevel, type StorageItem } from '$lib/storage';
 import { roleLabel, type User } from '$lib/types';
 // Several designs and folders opened to people at once, said by the owner (PUT /storage/access): who is named here gets it beside
 // whoever is named on each one already, or loses their name on all of them. One item's own list is StorageAccess.svelte.
 let {items,onclose,onsaved}:{items:StorageItem[];onclose:()=>void;onsaved:()=>void}=$props();
 let tab=$state<'give'|'take'>('give');let team=$state<User[]>([]);let loading=$state(true);let failed=$state('');let busy=$state(false);
 let chosen=$state<string[]>([]);let q=$state('');let level=$state<AccessLevel>('load');let minutes=$state('0');let hide=$state(false);
 onMount(async()=>{try{team=(await api<Reply<User[]>>('/team?limit=200')).data.filter(u=>u.role!=='owner')}catch(e){failed=(e as Error).message}finally{loading=false}});
 let folders=$derived(items.filter(i=>i.type==='folder').length);
 let offered=$derived(folders?levels.filter(l=>l[0]!=='once'):levels);
 // How many of the items name each person now: only those can be taken off.
 let named=$derived.by(()=>{const m=new Map<string,number>();for(const i of items)for(const g of i.access??[])m.set(g.user,(m.get(g.user)??0)+1);return m});
 let listed=$derived.by(()=>{const s=q.trim().toLowerCase();return team.filter(u=>(tab==='give'?u.active:named.has(u.id))&&(!s||`${u.name} ${roleLabel(u.role)}`.toLowerCase().includes(s)))});
 const flip=(id:string,on:boolean)=>chosen=on?[...new Set([...chosen,id])]:chosen.filter(x=>x!==id);
 async function save(){busy=true;
  // The API takes 200 items a request.
  try{const people=chosen.map(user=>({user,level,minutes:tab==='give'?Number(minutes)||undefined:undefined}));let last:Reply|undefined;
   for(let i=0;i<items.length;i+=200)last=await api<Reply>('/storage/access','PUT',{ids:items.slice(i,i+200).map(x=>x.id),people,remove:tab==='take',...(tab==='give'&&hide?{private:true}:{})});
   toast.success(items.length>200?`Access saved on ${items.length} items`:last?.message??'Access saved');onsaved();onclose()}
  catch(e){toast.error((e as Error).message)}finally{busy=false}}
</script>

<Dialog.Root bind:open={()=>true,v=>{if(!v)onclose()}}><Dialog.Content class="flex max-h-[92vh] flex-col gap-4 sm:max-w-lg"><Dialog.Header><Dialog.Title>Access to {items.length} {items.length===1?'item':'items'}</Dialog.Title><Dialog.Description>{tab==='give'?'The people you tick get this on every one of them. Whoever is named on them already stays.':'The people you tick lose their name on every one of them. What is in a folder they still have stays open to them.'}</Dialog.Description></Dialog.Header>
 <Tabs.Root value={tab} onValueChange={v=>{tab=v as typeof tab;chosen=[]}}><Tabs.List class="w-full"><Tabs.Trigger value="give" class="flex-1">Give access</Tabs.Trigger><Tabs.Trigger value="take" class="flex-1" disabled={!named.size}>Take access off</Tabs.Trigger></Tabs.List></Tabs.Root>
 <div class="-mx-1 grid min-h-0 gap-4 overflow-y-auto px-1">
  {#if team.length>8}<label class="relative"><Search class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" type="search" placeholder="Search a person or role" aria-label="Search people" bind:value={q}/></label>{/if}
  <div class="grid max-h-72 gap-0.5 overflow-y-auto rounded-md border p-1.5">{#each listed as u (u.id)}<label class="hover:bg-muted flex min-h-10 cursor-pointer items-center gap-2.5 rounded px-2 py-1.5"><Checkbox checked={chosen.includes(u.id)} onCheckedChange={v=>flip(u.id,!!v)}/><span class="min-w-0 flex-1"><span class="block truncate font-medium" translate="no">{u.name}</span><span class="label block truncate text-xs">{roleLabel(u.role)}</span></span>{#if named.get(u.id)}<span class="label shrink-0 text-xs">Named on {named.get(u.id)}</span>{/if}</label>
   {:else}<p class="label px-2 py-6 text-center">{loading?'Loading…':failed||(team.length?'Nobody matches':'Add people under Team first.')}</p>{/each}</div>
  {#if tab==='give'}<div class="grid gap-3 sm:grid-cols-2">
    <label class="grid gap-1.5"><span class="label">They may</span><NativeSelect class="w-full" bind:value={level}>{#each offered as [v,t] (v)}<option value={v}>{t}</option>{/each}</NativeSelect></label>
    <label class="grid gap-1.5"><span class="label">For how long</span><NativeSelect class="w-full" bind:value={minutes}>{#each spans as [n,t] (n)}<option value={String(n)}>{n?`For ${t}`:t}</option>{/each}</NativeSelect></label>
   </div>
   <SettingToggle bind:checked={hide} hint="Only you and the people named on each one see it. Links to them stop working.">Also make them private</SettingToggle>
   {#if minutes!=='0'}<p class="label text-sm">Once the time is over, they close to those people, even if they have the folder above.</p>{/if}{/if}
 </div>
 <div class="flex justify-end gap-2 border-t pt-3"><Button variant="outline" onclick={onclose}>Cancel</Button><Button disabled={busy||!chosen.length} onclick={()=>void save()}>{#if tab==='give'}<UserRoundCheck data-icon="inline-start"/>Give access{:else}<UserRoundX data-icon="inline-start"/>Take access off{/if}{chosen.length?` (${chosen.length})`:''}</Button></div>
</Dialog.Content></Dialog.Root>
