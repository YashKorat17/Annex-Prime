<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { UserCheck, UserPlus, UserX } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import Status from './Status.svelte';
 import TableMenu from './TableMenu.svelte';
 import type { User } from '$lib/types';
 let {users,current,add,toggle,busy}:{users:User[];current:User;add:()=>void;toggle:(u:User)=>void;busy:boolean}=$props();
 // The owner is the company's main account: it registered the company, its email is the company's, and nobody else can change or remove it.
 // Right-click a member (long-press on a phone) to activate or deactivate them, where you may.
 const canToggle=(u:User)=>u.role!=='owner'&&u.id!==current.id&&(current.role==='owner'||u.role!=='admin');
 const menu=(u:User)=>[canToggle(u)&&{label:u.active?'Deactivate':'Activate',icon:u.active?UserX:UserCheck,danger:u.active,disabled:busy,run:()=>toggle(u)}];
 const roles: Record<string,string>={owner:'Everything. The main account: nobody can change or remove it',admin:'Business and team',manager:'All business modules',accountant:'Customers, invoices, payments, expenses',staff:'Customers, estimates, orders',viewer:'Read only'};
</script>
<div class="flex flex-wrap items-center justify-between gap-2"><p class="label">The API checks permissions on every request. Deactivated members lose access at once.</p><Button onclick={add}><UserPlus data-icon="inline-start"/>Add member</Button></div>
<TableMenu rows={users} {menu} class="mt-4 overflow-x-auto rounded-lg border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Member</th><th>Role</th><th>Access</th><th>Status</th><th></th></tr></thead><tbody>
 {#each users as u,i (u.id)}<tr data-menu={i}><td><div class="font-medium">{u.name}{u.id===current.id?' (you)':''}</div><div class="label">{u.email}{u.username?` · ${u.username}`:' · no username yet'}</div></td><td class="capitalize">{u.role==='owner'?`Owner · main account${u.root?' · root':''}`:u.role}</td><td>{roles[u.role]}</td><td><Status value={u.active?'active':'inactive'}/></td><td>{#if canToggle(u)}<Button variant="outline" size="sm" disabled={busy} onclick={()=>toggle(u)}>{u.active?'Deactivate':'Activate'}</Button>{/if}</td></tr>{/each}
</tbody></Table.Root></TableMenu>
