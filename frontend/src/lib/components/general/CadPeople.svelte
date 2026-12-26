<script lang="ts">
 import { onMount } from 'svelte';
 import { Copy, Dices, UserPlus } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Tabs from '$lib/components/ui/tabs';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { api, type Reply } from '$lib/api';
 import type { Role } from '$lib/roles';
 import { ended, levels, spans, type AccessLevel, type StorageItem } from '$lib/storage';
 import { roleLabel, type User } from '$lib/types';
 import { patterns, title } from '$lib/validate';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Who works with the CAD designs, and a sign-in for one more: somebody who uploads, or only sees or downloads, every design or the folders
 // chosen here alone. A new person is a member of the team (Team) with a ready role that opens nothing else of the business. What they see
 // is given by name, which only the owner does (canManage): on home, the CAD Designer's own folder, for every design, or on single folders.
 // all is everything in that folder, with who is named on each.
 let {store,all,home,canManage,onclose,onsaved}:{store:WorkspaceStore;all:StorageItem[];home?:StorageItem;canManage:boolean;onclose:()=>void;onsaved:()=>void}=$props();
 let folders=$derived(all.filter(i=>i.type==='folder'&&(!home||i.parentId===home.id)));
 let team=$state<User[]>([]);let loading=$state(true);let busy=$state(false);let tab=$state('people');
 async function load(){try{team=(await api<Reply<User[]>>('/team?limit=200')).data.filter(u=>u.active)}catch(e){toast.error((e as Error).message)}finally{loading=false}}
 onMount(load);
 // What a person was given, as the owner sees it; nobody else is told who is named where.
 const everyDesign:Record<AccessLevel,string>={edit:'Uploads and changes every design',load:'Sees and downloads every design',once:'Sees every design',see:'Sees every design, no downloads'};
 const some=(n:number,one:string)=>n?`${n} ${n===1?one:`${one}s`}`:'';
 function reach(u:User){
  if(u.role==='owner')return 'Everything';
  if(!canManage)return '';
  const on=(i?:StorageItem)=>i?.access?.find(g=>g.user===u.id&&!ended(g.until)),whole=on(home),named=all.filter(on);
  const few=[some(named.filter(i=>i.type==='folder').length,'folder'),some(named.filter(i=>i.type==='file').length,'design')].filter(Boolean).join(', ');
  return [whole?everyDesign[whole.level]:'',few&&`${few} by name`].filter(Boolean).join(' · ')||'Nothing yet';
 }
 // ----- one more person -----
 type What='edit'|'load'|'see'|'folders';
 // The ready roles, under the names they have in Team → Roles: each opens the CAD Designer and nothing else of the business.
 const ready:Record<What,{label:string;role:string;about:string;perms:string[]}>={
  edit:{label:'Upload designs, and see them all',role:'CAD Designer',about:'Uploads and changes CAD designs; opens nothing else',perms:['designs:w','downloads:r']},
  load:{label:'See and download every design',role:'CAD Viewer',about:'Sees and downloads CAD designs; opens nothing else',perms:['designs:r','downloads:r']},
  see:{label:'See every design, without downloading',role:'CAD Look Only',about:'Sees CAD designs and their details, without downloads',perms:['designs:r']},
  folders:{label:'Only the folders I choose',role:'CAD Guest',about:'Only the files and folders given by name',perms:['downloads:r']},
 };
 let form=$state({name:'',email:'',username:'',password:'',what:'edit' as What,level:'load' as AccessLevel,minutes:'0',picked:[] as string[]});
 let made=$state<{name:string;username:string;password:string}|null>(null);
 function random(){const set='abcdefghjkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789',out=[] as string[];while(out.length<12){const [n]=crypto.getRandomValues(new Uint8Array(1));if(n<set.length*4)out.push(set[n%set.length])}form.password=out.join('')}
 async function roleFor(what:What){const w=ready[what],roles=(await api<Reply<Role[]>>('/roles')).data??[],same=(r:Role)=>[...r.perms].sort().join()===[...w.perms].sort().join();
  const has=roles.find(same);if(has)return has.id;
  // A role of the company's own may have the name already.
  const name=[w.role,`${w.role} 2`,`${w.role} 3`].find(n=>!roles.some(r=>r.name.toLowerCase()===n.toLowerCase()))??w.role;
  return (await api<Reply<Role>>('/roles','POST',{name,about:w.about,perms:w.perms})).data.id}
 async function add(e:SubmitEvent){e.preventDefault();
  const f=$state.snapshot(form);
  if(f.what==='folders'&&!f.picked.length){toast.error('Choose at least one folder');return}
  busy=true;
  try{
   const username=f.username.trim().toLowerCase(),user=(await api<Reply<User>>('/team','POST',{name:f.name,email:f.email,username,password:f.password,role:await roleFor(f.what)})).data;
   void store.refresh().catch(()=>{/* the next live update brings the team */});
   made={name:user.name,username,password:f.password};
   form={...form,name:'',email:'',username:'',password:'',picked:[]};
   const ids=f.what==='folders'?f.picked:home?[home.id]:[];
   if(canManage&&ids.length)await api('/storage/access','PUT',{ids,people:[f.what==='folders'?{user:user.id,level:f.level,minutes:Number(f.minutes)||undefined}:{user:user.id,level:f.what}]}).catch(err=>{throw new Error(`${user.name} was added, but the designs could not be given: ${(err as Error).message}`)});
   toast.success(`${user.name} can sign in now`);onsaved()}
  catch(err){toast.error((err as Error).message)}finally{busy=false;void load()}}
 async function copy(){if(!made)return;try{await navigator.clipboard.writeText(`${location.origin}/login\nUsername: ${made.username}\nPassword: ${made.password}`);toast.success('Sign-in details copied')}catch{toast.error('Could not copy the details')}}
</script>

<Dialog.Root bind:open={()=>true,v=>{if(!v&&!busy)onclose()}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-xl"><Dialog.Header><Dialog.Title>People of the CAD Designer</Dialog.Title><Dialog.Description>Everybody but the owner sees only the designs and folders they were given. Passwords, roles and switching a person off are under <a class="underline" href="/team">Team</a>.</Dialog.Description></Dialog.Header>
 <Tabs.Root bind:value={tab}>
  <Tabs.List class="w-full"><Tabs.Trigger value="people">People</Tabs.Trigger><Tabs.Trigger value="add">Add a person</Tabs.Trigger></Tabs.List>
  <Tabs.Content value="people" class="mt-3">
   <ul class="grid divide-y rounded-md border">{#each team as u (u.id)}<li class="flex flex-wrap items-center justify-between gap-x-4 gap-y-0.5 px-3 py-2"><div class="min-w-0"><p class="truncate font-medium" translate="no">{u.name}</p><p class="label truncate">{roleLabel(u.role)}{#if u.username} · <span translate="no">{u.username}</span>{/if}</p></div><span class="text-sm">{reach(u)}</span></li>{:else}<li class="label px-3 py-6 text-center">{loading?'Loading…':'Nobody yet.'}</li>{/each}</ul>
  </Tabs.Content>
  <Tabs.Content value="add" class="mt-3 grid gap-4">
   {#if made}<div class="grid gap-2 rounded-md border bg-muted/40 p-3" role="status"><p class="font-medium"><span translate="no">{made.name}</span> can sign in now</p><p class="text-sm">Username <b translate="no">{made.username}</b>, password <b translate="no">{made.password}</b>. The password is not shown again: give it to them privately.</p><Button size="sm" variant="outline" class="justify-self-start" onclick={copy}><Copy data-icon="inline-start"/>Copy sign-in details</Button></div>{/if}
   <form class="grid gap-4 sm:grid-cols-2" onsubmit={add} oninput={()=>made=null}>
    <label class="grid gap-1.5"><span class="label">Full name</span><Input bind:value={form.name} required minlength={2} maxlength={100} oninput={title}/></label>
    <label class="grid gap-1.5"><span class="label">Email</span><Input type="email" bind:value={form.email} required maxlength={254} autocomplete="off"/></label>
    <label class="grid gap-1.5"><span class="label">Username (it cannot change later)</span><Input bind:value={form.username} required pattern={patterns.username} minlength={3} maxlength={30} autocapitalize="none" autocomplete="off" placeholder="ramesh.cad" title="3–30 letters, numbers, dots, hyphens or underscores"/></label>
    <label class="grid gap-1.5"><span class="label">Password (8–72 characters)</span><span class="flex gap-1.5"><Input bind:value={form.password} required minlength={8} maxlength={72} autocapitalize="none" autocomplete="off"/><Button type="button" size="icon" variant="outline" title="Make a password" aria-label="Make a password" onclick={random}><Dices/></Button></span></label>
    <label class="grid gap-1.5 sm:col-span-2"><span class="label">What they may do</span><NativeSelect class="w-full" bind:value={form.what}>{#each Object.entries(ready) as [v,w] (v)}{#if v!=='folders'||canManage}<option value={v}>{w.label}</option>{/if}{/each}</NativeSelect></label>
    {#if form.what==='folders'}
     <fieldset class="grid gap-1.5 sm:col-span-2"><legend class="label mb-1.5">Folders</legend>
      {#if folders.length}<div class="grid max-h-52 gap-1 overflow-y-auto rounded-md border p-2">{#each folders as f (f.id)}<label class="hover:bg-muted flex items-center gap-2.5 rounded px-2 py-1.5"><Checkbox checked={form.picked.includes(f.id)} onCheckedChange={on=>form.picked=on?[...form.picked,f.id]:form.picked.filter(x=>x!==f.id)}/><span class="truncate" translate="no">{f.name}</span></label>{/each}</div>
      {:else}<p class="label rounded-md border border-dashed px-3 py-4 text-center">Make a folder on the CAD Designer page first.</p>{/if}</fieldset>
     <label class="grid gap-1.5"><span class="label">In those folders they may</span><NativeSelect class="w-full" bind:value={form.level}>{#each levels.filter(l=>l[0]!=='once') as [v,t] (v)}<option value={v}>{t}</option>{/each}</NativeSelect></label>
     <label class="grid gap-1.5"><span class="label">For</span><NativeSelect class="w-full" bind:value={form.minutes}>{#each spans as [n,t] (n)}<option value={String(n)}>{t}</option>{/each}</NativeSelect></label>
    {/if}
    {#if !canManage}<p class="label text-sm sm:col-span-2">They see no design until the owner gives them some.</p>{/if}
    <Button type="submit" class="sm:col-span-2" disabled={busy||(form.what==='folders'&&!folders.length)}><UserPlus data-icon="inline-start"/>{busy?'Adding…':'Add person'}</Button>
   </form>
  </Tabs.Content>
 </Tabs.Root></Dialog.Content></Dialog.Root>
