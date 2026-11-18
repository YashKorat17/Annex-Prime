<script lang="ts">
 import { onMount } from 'svelte';
 import { Tabs } from 'bits-ui';
 import { Crown, LockKeyhole, LockKeyholeOpen } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { route, go } from '$lib/router.svelte';
 import { lockRoot, rootLocked, rootState, unlockRoot } from '$lib/root';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import RootAccounts from './RootAccounts.svelte';
 import RootUsage from './RootUsage.svelte';
 import RootPlans from './RootPlans.svelte';
 import RootPrinting from './RootPrinting.svelte';
 import RootProblems from './RootProblems.svelte';
 import RootBlocks from './RootBlocks.svelte';
 import RootCategories from './RootCategories.svelte';
 // /root: the root account's console. The API decides who opens it (root.go), never this page: the root account, in the company it
 // registered, signed in on the master console (password and emailed code), with its password confirmed on this session lately (signing
// in counts). Anyone else is told Not found, and asking
 // counts against their device. The console locks itself after 15 minutes unused, and 2 hours after the password whatever.
 let {store,devices='/settings?tab=devices'}:{store:WorkspaceStore;devices?:string}=$props();
 const tabs=[['accounts','Users and accounts'],['usage','Usage and logs'],['plans','Plans'],['printing','Printing app'],['problems','Problem reports'],['blocks','Blocked devices'],['categories','Categories']] as const;
 let tab=$derived(tabs.some(([v])=>v===route.query.get('tab'))?route.query.get('tab')!:'accounts');
 // checking: asking the API whether this session has it open; refused: why the API will not open it here (another company…).
 let checking=$state(true);let open=$state(false);let until=$state('');let refused=$state('');let password=$state('');let busy=$state(false);
 const untilLabel=$derived(until?new Intl.DateTimeFormat('en-IN',{hour:'2-digit',minute:'2-digit'}).format(new Date(until)):'');
 async function check(){checking=true;refused='';try{const s=await rootState();open=s.unlocked;until=s.until??''}catch(e){open=false;refused=(e as Error).message}finally{checking=false}}
 onMount(check);
 // Any call of the tabs that hears 428 locks the page again: the password is asked once more.
 function locked(e:unknown){if(rootLocked(e)){open=false;until='';toast.info('The root console locked. Confirm your password to go on.');return true}return false}
 async function unlock(e:SubmitEvent){e.preventDefault();busy=true;try{const s=await unlockRoot(password);open=s.unlocked;until=s.until??'';password=''}catch(err){toast.error((err as Error).message)}finally{busy=false}}
 async function lock(){try{await lockRoot()}catch{/* it locks by itself */}open=false;until=''}
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-center justify-between gap-3">
  <div class="flex items-center gap-3"><span class="grid size-10 place-items-center rounded-lg bg-black text-white"><Crown class="size-5"/></span><div><h2 class="text-xl font-semibold">Root console</h2><p class="label">Every user of AnnexOne and their usage, kept activity logs, plans and subscriptions, problem reports and blocked devices.</p></div></div>
  {#if open}<div class="flex items-center gap-2"><span class="label inline-flex items-center gap-1.5"><LockKeyholeOpen class="size-4"/>Open{untilLabel?` · locks by ${untilLabel} if unused`:''}</span><Button variant="outline" size="sm" onclick={lock}><LockKeyhole data-icon="inline-start"/>Lock</Button></div>{/if}
 </div>
 {#if checking}<p class="label py-10 text-center">Checking…</p>
 {:else if refused}<div class="grid max-w-xl gap-2 rounded-lg border p-5"><p class="font-medium">The root console does not open here</p><p class="label">{refused}</p>{#if devices}<div><Button variant="outline" size="sm" href={devices}>Devices and safety</Button></div>{/if}</div>
 {:else if !open}
  <form class="grid max-w-md gap-3 rounded-lg border p-5" onsubmit={unlock}>
   <div class="flex items-center gap-2"><LockKeyhole class="size-5"/><h3 class="font-semibold">Confirm it is you</h3></div>
   <p class="label">The root console holds every company's people and plans. Enter your account's password to open it on this device for a while.</p>
   <label class="field"><span class="label">Password</span><Input type="password" bind:value={password} required maxlength={72} autocomplete="current-password"/></label>
   <Button type="submit" disabled={busy||!password}>{busy?'Checking…':'Open root console'}</Button>
  </form>
 {:else}
  <Tabs.Root value={tab} onValueChange={v=>go(`/root?tab=${v}`,true)} class="grid gap-3">
   <Tabs.List class="flex gap-1 overflow-x-auto overflow-y-hidden border-b" aria-label="Root console">
    {#each tabs as [value,label] (value)}<Tabs.Trigger {value} class="-mb-px shrink-0 border-b-2 border-transparent px-3 py-2 text-sm font-medium text-muted-foreground hover:text-black data-[state=active]:border-black data-[state=active]:text-black">{label}</Tabs.Trigger>{/each}
   </Tabs.List>
   <!-- Each tab loads when it opens, and again when the API says something changed (store.changes.root). -->
   <Tabs.Content value="accounts">{#if tab==='accounts'}<RootAccounts {store} {locked}/>{/if}</Tabs.Content>
   <Tabs.Content value="usage">{#if tab==='usage'}<RootUsage {store} {locked}/>{/if}</Tabs.Content>
   <Tabs.Content value="plans">{#if tab==='plans'}<RootPlans {locked}/>{/if}</Tabs.Content>
   <Tabs.Content value="printing">{#if tab==='printing'}<RootPrinting {store} {locked}/>{/if}</Tabs.Content>
   <Tabs.Content value="problems">{#if tab==='problems'}<RootProblems {store} {locked}/>{/if}</Tabs.Content>
   <Tabs.Content value="blocks">{#if tab==='blocks'}<RootBlocks {store} {locked}/>{/if}</Tabs.Content>
   <Tabs.Content value="categories">{#if tab==='categories'}<RootCategories {store} {locked}/>{/if}</Tabs.Content>
  </Tabs.Root>
 {/if}
</div>
