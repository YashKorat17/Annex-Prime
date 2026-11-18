<script lang="ts">
 import { onMount } from 'svelte';
 import { Tabs } from 'bits-ui';
 import { Crown, DatabaseBackup, LogOut, MonitorSmartphone, ShieldCheck } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Toaster } from '$lib/components/ui/sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { api, onSignedOut, type AuthResponse } from '$lib/api';
 import { route, go } from '$lib/router.svelte';
 import { WorkspaceStore } from '$lib/workspace.svelte';
 import RootConsole from '../RootConsole.svelte';
 import Backups from '../Backups.svelte';
 import Devices from '../Devices.svelte';
 // The master console, master.<DOMAIN>: the root account's own service. It signs in with the password alone (no M-Pin), and its session
 // opens this address only; the API refuses every other account here, and has nothing of the workspace (backend master.go).
 const store=new WorkspaceStore();store.master=true;
 let ready=$state(false);let startError=$state('');let busy=$state(false);let error=$state('');
 const pages=[['console','Root console',Crown],['backups','Backups',DatabaseBackup],['devices','Devices',MonitorSmartphone]] as const;
 let page=$derived(route.path==='/backups'?'backups':route.path==='/devices'?'devices':'console');
 function start(){startError='';ready=false;store.init().catch(e=>startError=(e as Error).message).finally(()=>ready=true)}
 onMount(()=>{onSignedOut(()=>{if(store.user){store.signedOut();toast.error('Your session ended. Please sign in again.')}});start();document.title='AnnexOne Master'});
 async function signIn(e:SubmitEvent){e.preventDefault();error='';busy=true;const f=Object.fromEntries(new FormData(e.currentTarget as HTMLFormElement));
  try{const auth=await api<AuthResponse>('/auth/login','POST',f);if(!auth.root){await api('/auth/logout','POST').catch(()=>{});error='Email, username or password is incorrect';return}await store.authenticate(auth);toast.success('Signed in to the master console')}
  catch(err){error=(err as Error).message}finally{busy=false}}
 async function logout(){try{await store.logout()}catch{/* signed out here anyway */}go('/',true)}
</script>

<Toaster position="bottom-right" closeButton/>
{#if !ready}<div class="grid min-h-dvh place-items-center"><span class="label">Loading the master console…</span></div>
{:else if startError&&!store.user}<div class="grid min-h-dvh place-items-center p-4"><div class="grid max-w-sm justify-items-center gap-3 text-center"><p class="font-medium">The master console could not open</p><p class="label">{startError}</p><Button onclick={start}>Try again</Button></div></div>
{:else if !store.user}
 <main class="grid min-h-dvh place-items-center bg-neutral-950 p-4">
  <form class="grid w-full max-w-sm gap-4 rounded-2xl bg-white p-6 shadow-2xl dark:bg-card" onsubmit={signIn}>
   <div class="flex items-center gap-3"><span class="grid size-10 place-items-center rounded-lg bg-black text-white"><ShieldCheck class="size-5"/></span><div><h1 class="text-lg font-semibold">AnnexOne Master</h1><p class="label text-xs">The root account's console. Every sign-in here is logged.</p></div></div>
   <label class="field"><span class="label">Email or username</span><Input name="login" required maxlength={254} autocomplete="username" autocapitalize="none"/></label>
   <label class="field"><span class="label">Password</span><Input name="password" type="password" required maxlength={72} autocomplete="current-password"/></label>
   {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
   <Button type="submit" disabled={busy}>{busy?'Signing in…':'Sign in'}</Button>
  </form>
 </main>
{:else}
 <div class="min-h-dvh">
  <header class="sticky top-0 z-20 flex h-14 items-center gap-3 border-b bg-white/95 px-4 backdrop-blur dark:bg-background/95">
   <span class="grid size-8 place-items-center rounded-md bg-black text-white"><Crown class="size-4"/></span><span class="font-semibold">AnnexOne Master</span>
   <span class="label ml-auto hidden truncate text-sm sm:inline">{store.user.name} · {store.user.email}</span>
   <Button variant="outline" size="sm" onclick={logout}><LogOut data-icon="inline-start"/>Sign out</Button>
  </header>
  <main class="mx-auto grid max-w-7xl gap-4 p-4 sm:p-6">
   <Tabs.Root value={page} onValueChange={v=>go(v==='console'?'/':`/${v}`)} class="grid gap-4">
    <Tabs.List class="flex gap-1 overflow-x-auto border-b" aria-label="Master console">
     {#each pages as [value,label,Icon] (value)}<Tabs.Trigger {value} class="-mb-px inline-flex shrink-0 items-center gap-1.5 border-b-2 border-transparent px-3 py-2 text-sm font-medium text-muted-foreground hover:text-black data-[state=active]:border-black data-[state=active]:text-black"><Icon class="size-4"/>{label}</Tabs.Trigger>{/each}
    </Tabs.List>
    <Tabs.Content value="console">{#if page==='console'}<RootConsole {store} devices="/devices"/>{/if}</Tabs.Content>
    <Tabs.Content value="backups">{#if page==='backups'}<Backups {store}/>{/if}</Tabs.Content>
    <Tabs.Content value="devices">{#if page==='devices'}<Devices {store} {logout}/>{/if}</Tabs.Content>
   </Tabs.Root>
  </main>
 </div>
{/if}
