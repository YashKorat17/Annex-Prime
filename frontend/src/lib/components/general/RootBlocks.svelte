<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { untrack } from 'svelte';
 import { LockKeyhole, LockKeyholeOpen } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { blockRunning, keepBlock, liftBlock, rootBlocks, type BlockList } from '$lib/root';
 import { whenLabel, type Block } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Blocked devices (block.rs): what the API's guards saw as suspicious (another site's page, a forged token, other companies' IDs,
 // a role's closed routes, floods, sign-ins the risk check dropped, the root console asked for by anyone else) gives the browser
 // points; enough in an hour block it. Lift a block to let it in again, or keep one until you lift it.
 let {store,locked}:{store:WorkspaceStore;locked:(e:unknown)=>boolean}=$props();
 let list=$state<BlockList|null>(null);let loading=$state(true);let busy=$state('');
 async function load(){loading=true;try{list=await rootBlocks()}catch(e){if(!locked(e))toast.error((e as Error).message)}finally{loading=false}}
 $effect(()=>{void store.changes.root;untrack(()=>void load())});
 let rows=$derived([...(list?.blocks??[])].sort((a,b)=>Number(blockRunning(b))-Number(blockRunning(a))));
 async function act(b:Block,call:()=>Promise<{message:string}>){busy=b.id;try{toast.success((await call()).message);await load()}catch(e){if(!locked(e))toast.error((e as Error).message)}finally{busy=''}}
 const stateText=(b:Block)=>b.liftedAt?`Lifted ${whenLabel(b.liftedAt)}${b.liftedBy?` by ${b.liftedBy}`:''}`:!b.until?'Until you lift it':blockRunning(b)?`Until ${whenLabel(b.until)}`:`Ended ${whenLabel(b.until)}`;
</script>

<div class="grid gap-3">
 {#if list}<p class="label max-w-3xl">A browser is blocked for {list.deviceHours} hours at {list.deviceStrikes} suspicious points within an hour, and its sessions there end. A client (one address and connection kind) is blocked for {list.clientHours} hour at {list.clientStrikes} points, except for browsers that signed in here before, so one bad device does not lock out a shop's whole team. Your own main device is never blocked.</p>{/if}
 <div class="overflow-x-auto rounded-2xl border px-2">{#if rows.length}<Table.Root class="data-table w-full"><thead><tr><th>When</th><th>Blocked</th><th>Whose</th><th>Why</th><th>Status</th><th class="text-right">Manage</th></tr></thead><tbody>
  {#each rows as b (b.id)}<tr>
   <td class="whitespace-nowrap">{whenLabel(b.at)}</td>
   <td><div class="font-medium">{b.device}</div><div class="label tabular-nums">{b.ip} · {b.kind==='device'?'this browser':'this address and connection'}</div></td>
   <td>{#if b.user}<div>{b.user}</div>{/if}{#if b.company}<div class="label">{b.company}</div>{/if}{#if !b.user&&!b.company}<span class="label">Not signed in</span>{/if}</td>
   <td><div class="tabular-nums">{b.points} points</div>{#each b.reasons??[] as r}<div class="label">{r}</div>{/each}</td>
   <td>{#if blockRunning(b)}<Badge>Blocked</Badge>{/if}<div class="label">{stateText(b)}</div></td>
   <td><div class="flex justify-end gap-1">{#if blockRunning(b)}
    {#if b.until}<Button size="sm" variant="ghost" disabled={!!busy} title="Keep it blocked until you lift it" onclick={()=>act(b,()=>keepBlock(b.id))}><LockKeyhole data-icon="inline-start"/>Keep</Button>{/if}
    <Button size="sm" variant="outline" disabled={!!busy} onclick={()=>act(b,()=>liftBlock(b.id))}><LockKeyholeOpen data-icon="inline-start"/>{busy===b.id?'Lifting…':'Lift'}</Button>
   {/if}</div></td>
  </tr>{/each}
 </tbody></Table.Root>{:else}<p class="label px-2 py-8 text-center">{loading?'Loading…':'No device has been blocked.'}</p>{/if}</div>
</div>
