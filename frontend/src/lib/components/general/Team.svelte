<script lang="ts">
 import { untrack } from 'svelte';
 import { HardDriveUpload, KeyRound, Pencil, Plus, Trash2, UserCheck, UserPlus, UserX } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Table from '$lib/components/ui/table';
 import * as Tabs from '$lib/components/ui/tabs';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import Status from './Status.svelte';
 import TableMenu from './TableMenu.svelte';
 import { api, type Reply } from '$lib/api';
 import { areaNeeds, areas, levelOf, permsText, type Role, type RoleLevel } from '$lib/roles';
 import { bytes, hasFeature, kindFeatures, roleLabel, type User } from '$lib/types';
 import { patterns, title } from '$lib/validate';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Team: who signs in to the company, what each may open, and the company's own roles. The owner is the company's main account: it
 // registered the company, its email is the company's, and nobody else can change or remove it.
 let {store,current}:{store:WorkspaceStore;current:User}=$props();
 let users=$derived(store.data.team);
 let loaded=$state(untrack(()=>store.data.team.length>0));
 $effect(()=>{untrack(()=>void store.loadTeam().then(()=>loaded=true).catch(e=>toast.error((e as Error).message)))});
 let roles=$state<Role[]>([]);let busy=$state(false);let tab=$state('members');
 $effect(()=>{void store.changes.roles;untrack(()=>void loadRoles())});
 async function loadRoles(){try{roles=(await api<Reply<Role[]>>('/roles')).data??[]}catch(e){toast.error((e as Error).message)}}
 async function run(call:()=>Promise<unknown>){busy=true;try{toast.success((await call() as Reply)?.message||'Saved');return true}catch(e){toast.error((e as Error).message);return false}finally{busy=false}}
 // The roles every company has, and what each opens.
 const builtIn:[string,string,string][]=[['staff','Staff','Customers, estimates, orders'],['accountant','Accountant','Customers, invoices, payments, expenses'],['manager','Manager','All business modules'],['viewer','Viewer','Read only'],['admin','Administrator','Business and team']];
 const opens=(u:User)=>u.role==='owner'?'Everything. The main account: nobody can change or remove it':u.role.includes('{')?permsText(u.role.split('{')[1].replace('}','').split(',')):builtIn.find(x=>x[0]===u.role)?.[2]??'';
 const canChange=(u:User)=>u.role!=='owner'&&u.id!==current.id&&(current.role==='owner'||u.role!=='admin');
 // ----- upload limit: how much of Storage and the CAD Designer a member's own files may fill; blank is no limit of their own. The company's
 // limit holds for everybody beside it, and the owner has only that one. -----
 let limitFor=$state<User|null>(null);let limitMb=$state<number|null>();
 const setLimit=(u:User)=>{limitFor=u;limitMb=u.uploadMb||undefined};
 const limitText=(u:User)=>u.uploadMb?`${bytes(u.uploadedBytes??0)} of ${bytes(u.uploadMb*1048576)}`:`${bytes(u.uploadedBytes??0)}, no limit`;
 async function saveLimit(e:SubmitEvent){e.preventDefault();const u=limitFor;if(u&&await run(()=>store.setUser(u,{uploadMb:limitMb||0})))limitFor=null}
 // Right-click a member (long-press on a phone) for the same choices.
 const menu=(u:User)=>canChange(u)?[{label:'Upload limit',icon:HardDriveUpload,disabled:busy,run:()=>setLimit(u)},{label:'New password',icon:KeyRound,disabled:busy,run:()=>{passwordFor=u}},{label:u.active?'Deactivate':'Activate',icon:u.active?UserX:UserCheck,danger:u.active,disabled:busy,run:()=>toggle(u)}]:[];
 const toggle=(u:User)=>void run(()=>store.setUser(u,{active:!u.active}));
 async function setRole(u:User,e:Event&{currentTarget:HTMLSelectElement}){const el=e.currentTarget;if(!await run(()=>store.setUser(u,{role:el.value})))el.value=u.roleId||u.role}
 // ----- adding a member, and a new password for one -----
 let addOpen=$state(false);let passwordFor=$state<User|null>(null);
 const text=(f:FormData,k:string)=>String(f.get(k)??'');
 async function add(e:SubmitEvent){e.preventDefault();const f=new FormData(e.currentTarget as HTMLFormElement);
  if(await run(()=>store.addUser({name:text(f,'name'),email:text(f,'email'),username:text(f,'username').trim().toLowerCase(),password:text(f,'password'),role:text(f,'role'),uploadMb:Number(text(f,'uploadMb'))||0})))addOpen=false}
 async function reset(e:SubmitEvent){e.preventDefault();const u=passwordFor,f=new FormData(e.currentTarget as HTMLFormElement);if(u&&await run(()=>api(`/team/${u.id}/password`,'POST',{password:text(f,'password')})))passwordFor=null}
 // ----- a role of the company's own -----
 let editing=$state<{id:string;name:string;about:string;perms:string[]}|null>(null);let deleting=$state<Role|null>(null);
 const groups=[...new Set(areas.map(a=>a.group))];
 // What the account's plan leaves out cannot be given.
 const offered=(g:string)=>areas.filter(a=>a.group===g&&hasFeature(kindFeatures[a.key]??''));
 const members=(r:Role)=>users.filter(u=>u.roleId===r.id).length;
 const start=(r?:Role)=>{editing=r?{id:r.id,name:r.name,about:r.about??'',perms:[...r.perms]}:{id:'',name:'',about:'',perms:[]}};
 function setLevel(key:string,v:RoleLevel){if(!editing)return;let perms=editing.perms.filter(p=>!p.startsWith(key+':'));if(v){perms=[...perms,`${key}:${v}`];if(v==='w')for(const n of areaNeeds[key]??[])if(!levelOf(perms,n))perms.push(`${n}:r`)}editing.perms=perms}
 async function saveRole(e:SubmitEvent){e.preventDefault();const r=editing;if(!r)return;
  if(await run(()=>api(r.id?`/roles/${r.id}`:'/roles',r.id?'PATCH':'POST',{name:r.name,about:r.about,perms:r.perms}))){editing=null;await loadRoles();if(r.id)void store.loadTeam().catch(()=>{})}}
 async function removeRole(){const r=deleting;if(r&&await run(()=>api(`/roles/${r.id}`,'DELETE'))){deleting=null;await loadRoles()}}
</script>

{#snippet roleOptions(admin:boolean)}
 {#each builtIn.filter(x=>x[0]!=='admin'||admin) as [value,label,what] (value)}<option {value}>{label}: {what.toLowerCase()}</option>{/each}
 {#if roles.length}<optgroup label="Your own roles">{#each roles as r (r.id)}<option value={r.id}>{r.name}</option>{/each}</optgroup>{/if}
{/snippet}

<Tabs.Root bind:value={tab}>
 <div class="flex flex-wrap items-center justify-between gap-2">
  <Tabs.List><Tabs.Trigger value="members">Members</Tabs.Trigger><Tabs.Trigger value="roles">Roles</Tabs.Trigger></Tabs.List>
  {#if tab==='members'}<Button onclick={()=>addOpen=true}><UserPlus data-icon="inline-start"/>Add member</Button>{:else}<Button onclick={()=>start()}><Plus data-icon="inline-start"/>New role</Button>{/if}
 </div>
 <Tabs.Content value="members" class="mt-3 grid gap-3">
  <p class="label">The API checks permissions on every request. Deactivated members lose access at once; a changed role opens its pages at once.</p>
  <TableMenu rows={users} {menu} class="overflow-x-auto rounded-lg border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Member</th><th>Role</th><th>Opens</th><th>Files kept</th><th>Status</th><th></th></tr></thead><tbody>
   {#each users as u,i (u.id)}<tr data-menu={i}>
    <td><div class="font-medium" translate="no">{u.name}{u.id===current.id?' (you)':''}</div><div class="label" translate="no">{u.email}{u.username?` · ${u.username}`:' · no username yet'}</div></td>
    <td class="min-w-40">{#if canChange(u)}<NativeSelect size="sm" aria-label={`Role of ${u.name}`} value={u.roleId||u.role} disabled={busy} onchange={e=>setRole(u,e)}>{#each builtIn.filter(x=>x[0]!=='admin'||current.role==='owner') as [value,label] (value)}<option {value}>{label}</option>{/each}{#each roles as r (r.id)}<option value={r.id}>{r.name}</option>{/each}</NativeSelect>{:else}<span class="capitalize">{u.role==='owner'?`Owner · main account${u.root?' · root':''}`:roleLabel(u.role)}</span>{/if}</td>
    <td class="max-w-72 whitespace-normal">{opens(u)}</td>
    <td class="whitespace-nowrap tabular-nums">{#if canChange(u)}<Button variant="link" class={['h-auto p-0 font-normal',u.uploadMb&&(u.uploadedBytes??0)>=u.uploadMb*1048576?'text-destructive':'text-foreground']} title="Change the upload limit" disabled={busy} onclick={()=>setLimit(u)}>{limitText(u)}</Button>{:else}{u.role==='owner'?bytes(u.uploadedBytes??0):limitText(u)}{/if}</td>
    <td><Status value={u.active?'active':'inactive'}/></td>
    <td>{#if canChange(u)}<div class="flex justify-end gap-1.5"><Button variant="outline" size="sm" disabled={busy} onclick={()=>passwordFor=u}>New password</Button><Button variant="outline" size="sm" disabled={busy} onclick={()=>toggle(u)}>{u.active?'Deactivate':'Activate'}</Button></div>{/if}</td>
   </tr>{:else}{#if !loaded}{#each {length:3} as _,i (i)}<tr><td colspan="6"><Skeleton class="h-10 w-full"/></td></tr>{/each}{/if}{/each}
  </tbody></Table.Root></TableMenu>
 </Tabs.Content>
 <Tabs.Content value="roles" class="mt-3 grid gap-3">
  <p class="label">A role of your own opens only what you tick: a CAD designer with the CAD Designer alone, a cashier with retail bills. Files and designs are given to a person by name, in Storage and the CAD Designer. Give it to a member under Members.</p>
  {#if roles.length}<div class="grid gap-3 md:grid-cols-2">{#each roles as r (r.id)}
   <div class="grid content-start gap-2 rounded-lg border bg-white p-4">
    <div class="flex items-start justify-between gap-2"><div class="min-w-0"><p class="truncate font-medium" translate="no">{r.name}</p><p class="label">{members(r)===1?'1 member':`${members(r)} members`}</p></div>
     <div class="flex gap-1"><Button variant="ghost" size="icon-sm" aria-label={`Edit ${r.name}`} onclick={()=>start(r)}><Pencil/></Button><Button variant="ghost" size="icon-sm" aria-label={`Delete ${r.name}`} onclick={()=>deleting=r}><Trash2/></Button></div></div>
    {#if r.about}<p class="text-sm">{r.about}</p>{/if}<p class="label">{permsText(r.perms)}</p>
   </div>{/each}</div>
  {:else}<p class="label rounded-lg border border-dashed px-4 py-10 text-center">No roles of your own yet.</p>{/if}
 </Tabs.Content>
</Tabs.Root>

<Dialog.Root bind:open={addOpen}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Add team member</Dialog.Title><Dialog.Description>Share the username and password with them privately. They can change the password with “Forgot password”.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={add}>
  <label class="grid gap-1.5"><span class="label">Full name</span><Input name="name" required minlength={2} maxlength={100} oninput={title}/></label>
  <label class="grid gap-1.5"><span class="label">Email</span><Input name="email" type="email" required maxlength={254}/></label>
  <label class="grid gap-1.5"><span class="label">Username (they sign in with it; it cannot change later)</span><Input name="username" required pattern={patterns.username} minlength={3} maxlength={30} autocapitalize="none" autocomplete="off" placeholder="ramesh.patel" title="3–30 letters, numbers, dots, hyphens or underscores"/></label>
  <label class="grid gap-1.5"><span class="label">Role</span><NativeSelect class="w-full" name="role">{@render roleOptions(current.role==='owner')}</NativeSelect></label>
  <label class="grid gap-1.5"><span class="label">Initial password (8–72 characters)</span><Input name="password" type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
  <label class="grid gap-1.5"><span class="label">Upload limit in MB (optional)</span><Input name="uploadMb" type="number" inputmode="numeric" min="1" max="1048576" step="1" placeholder="No limit of their own"/></label>
  <Button type="submit" disabled={busy}>{busy?'Adding…':'Add member'}</Button>
 </form></Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={()=>!!limitFor,v=>{if(!v)limitFor=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Upload limit for {limitFor?.name}</Dialog.Title><Dialog.Description>How much their own files may fill in Storage and the CAD Designer. Files they have already stay, even above the limit; they only cannot add more. Photos on products and bills do not count.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={saveLimit}>
  <label class="grid gap-1.5"><span class="label">Limit in MB (1024 MB is 1 GB); blank: no limit of their own</span><Input type="number" inputmode="numeric" min="0" max="1048576" step="1" placeholder="No limit of their own" bind:value={limitMb}/></label>
  <p class="label tabular-nums">Their files take {bytes(limitFor?.uploadedBytes??0)} now.</p>
  <Button type="submit" disabled={busy}>Save limit</Button>
 </form></Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={()=>!!passwordFor,v=>{if(!v)passwordFor=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>New password for {passwordFor?.name}</Dialog.Title><Dialog.Description>They are signed out on every device, and their M-Pins are removed. Share the new password with them privately.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={reset}>
  <label class="grid gap-1.5"><span class="label">New password (8–72 characters)</span><Input name="password" type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
  <Button type="submit" disabled={busy}>Set password</Button>
 </form></Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={()=>!!editing,v=>{if(!v)editing=null}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl"><Dialog.Header><Dialog.Title>{editing?.id?'Edit role':'New role'}</Dialog.Title><Dialog.Description>Look: see it. Change: add, edit and delete too. Everything else stays closed, in the app and in the API.</Dialog.Description></Dialog.Header>
 {#if editing}{const role=$derived(editing)}<form class="grid gap-4" onsubmit={saveRole}>
  <div class="grid gap-4 sm:grid-cols-2"><label class="grid gap-1.5"><span class="label">Name</span><Input bind:value={role.name} required minlength={2} maxlength={40} placeholder="Wax Department" oninput={title}/></label>
   <label class="grid gap-1.5"><span class="label">What it is for (optional)</span><Input bind:value={role.about} maxlength={200}/></label></div>
  {#each groups as g (g)}{#if offered(g).length}<section class="grid gap-1"><h3 class="label font-medium tracking-wide uppercase">{g}</h3>
   {#each offered(g) as a (a.key)}<div class="flex flex-wrap items-center justify-between gap-x-4 gap-y-1.5 border-b py-2 last:border-0"><div class="min-w-0 flex-1 basis-56"><p class="font-medium">{a.label}</p><p class="label">{a.about}</p></div>
    <ToggleGroup.Root type="single" variant="outline" size="sm" value={(a.readOnly&&levelOf(role.perms,a.key)?'r':levelOf(role.perms,a.key))||'-'} onValueChange={v=>setLevel(a.key,(v==='-'?'':v||levelOf(role.perms,a.key)) as RoleLevel)} aria-label={a.label}><ToggleGroup.Item value="-">Closed</ToggleGroup.Item><ToggleGroup.Item value="r">Look</ToggleGroup.Item>{#if !a.readOnly}<ToggleGroup.Item value="w">Change</ToggleGroup.Item>{/if}</ToggleGroup.Root></div>{/each}
  </section>{/if}{/each}
  <Button type="submit" disabled={busy||!role.perms.length}>{role.id?'Save role':'Create role'}</Button>
 </form>{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={()=>!!deleting,v=>{if(!v)deleting=null}}><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Delete {deleting?.name}?</Dialog.Title><Dialog.Description>{deleting&&members(deleting)?'Members still have this role: give them another one first.':'Nobody has this role. It cannot be undone.'}</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="outline" onclick={()=>deleting=null}>Cancel</Button><Button variant="destructive" disabled={busy||!!(deleting&&members(deleting))} onclick={removeRole}>Delete</Button></div></Dialog.Content></Dialog.Root>
