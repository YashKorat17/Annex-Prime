<script lang="ts">
 import { onMount } from 'svelte';
 import * as Tabs from '$lib/components/ui/tabs';
 import { ArrowLeft, Crown, Database, DatabaseBackup, LogOut, MailCheck, ShieldCheck } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Toaster } from '$lib/components/ui/sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { api, onSignedOut, type AuthResponse, type Reply } from '$lib/api';
 import { route, go } from '$lib/router.svelte';
 import { WorkspaceStore } from '$lib/workspace.svelte';
 import RootConsole from '../general/RootConsole.svelte';
 import ThemeSwitch from '../general/ThemeSwitch.svelte';
 import RootData from '../general/RootData.svelte';
 import Backups from '../general/Backups.svelte';
 // The master console, master.<DOMAIN>: the root account's own service. It signs in with the password and then a 10-digit code emailed to
 // the root account (no M-Pin, no main device), and its session opens this address only; the API refuses every other account here, and
 // has nothing of the workspace (backend root.rs). A server that holds nothing yet has no account to sign in to: it opens for the email
 // its .env names as root, with the password they choose here (backend auth.rs open_first).
 const store=new WorkspaceStore();store.master=true;
 let ready=$state(false);let startError=$state('');let busy=$state(false);let error=$state('');
 // step: the password first; once it is right the API emails a code, and the same sign-in goes again with it.
 let step=$state<'password'|'code'>('password');let login=$state('');let password=$state('');let code=$state('');let sent=$state('');let digits=$state(10);
 let fresh=$state(false);
 const pages=[['console','Root console',Crown],['data','All data',Database],['backups','Backups',DatabaseBackup]] as const;
 let page=$derived(route.path==='/backups'?'backups':route.path==='/data'?'data':'console');
 const askFirst=()=>api<Reply<{first:boolean}>>('/auth/first').then(r=>{fresh=r.data.first},()=>{/* the sign-in works all the same */});
 function start(){startError='';ready=false;store.init().then(()=>store.user?undefined:askFirst()).catch(e=>startError=(e as Error).message).finally(()=>ready=true)}
 onMount(()=>{onSignedOut(()=>{if(store.user)void store.sessionLost().then(kept=>{if(!kept&&store.user){store.signedOut();toast.error('Your session ended. Please sign in again.')}})});start();document.title='AnnexOne Master'});
 type Login=AuthResponse&{codeNeeded?:boolean;digits?:number};
 async function signIn(e:SubmitEvent){e.preventDefault();error='';busy=true;
  try{const auth=await api<Login>('/auth/login','POST',{login,password,...(step==='code'?{code:code.trim()}:{})});
   if(auth.codeNeeded){step='code';sent=auth.message??'';digits=auth.digits??10;code='';return}
   if(!auth.root){await api('/auth/logout','POST').catch(()=>{});error='Email, username or password is incorrect';return}
   // A new server is empty: what comes next is bringing the data of the old one.
   const first=fresh;await store.authenticate(auth);password='';code='';step='password';fresh=false;if(first)go('/backups');toast.success(first?'This server is yours. Upload the database and the files of the old one here.':'Signed in to the master console')}
  catch(err){error=(err as Error).message}finally{busy=false}}
 async function resend(){error='';busy=true;try{const r=await api<Login>('/auth/login','POST',{login,password});sent=r.message??'';toast.success('A new code is on its way')}catch(err){error=(err as Error).message}finally{busy=false}}
 function back(){step='password';code='';error='';sent=''}
 async function logout(){try{await store.logout()}catch(e){toast.error(`You are still signed in on this device. ${(e as Error).message}`);return}go('/',true)}
</script>

<Toaster position="bottom-right" closeButton/>
{#if !ready}<div class="grid min-h-dvh place-items-center"><span class="label">Loading the master console…</span></div>
{:else if startError&&!store.user}<div class="grid min-h-dvh place-items-center p-4"><div class="grid max-w-sm justify-items-center gap-3 text-center"><p class="font-medium">The master console could not open</p><p class="label">{startError}</p><Button onclick={start}>Try again</Button></div></div>
{:else if !store.user}
 <main class="grid min-h-dvh place-items-center bg-neutral-950 p-4">
  <form class="grid w-full max-w-sm gap-4 rounded-2xl bg-white p-6 shadow-2xl dark:bg-card" onsubmit={signIn}>
   <div class="flex items-center gap-3"><span class="grid size-10 place-items-center rounded-lg bg-black text-white">{#if step==='code'}<MailCheck class="size-5"/>{:else}<ShieldCheck class="size-5"/>{/if}</span><div><h1 class="text-lg font-semibold">AnnexOne Master</h1><p class="label text-xs">{step==='code'?'Step 2 of 2 · the code from your email':fresh?'A new server, with no data yet':'Step 1 of 2 · your password. Every sign-in here is logged.'}</p></div></div>
   {#if step==='password'}
    {#if fresh}<p class="rounded-lg bg-muted p-3 text-sm">Its root account is the email in ROOT_EMAIL of the server's .env file. Enter that email and choose a password; a code comes by email.</p>{/if}
    <label class="field"><span class="label">{fresh?'Email':'Email or username'}</span><Input name="login" required maxlength={254} autocomplete="username" autocapitalize="none" bind:value={login}/></label>
    <label class="field"><span class="label">{fresh?'Choose a password (8 characters or more)':'Password'}</span><Input name="password" type="password" required minlength={fresh?8:undefined} maxlength={72} autocomplete={fresh?'new-password':'current-password'} bind:value={password}/></label>
   {:else}
    <p class="rounded-lg bg-muted p-3 text-sm">{sent||`We emailed you a ${digits}-digit code.`}</p>
    <label class="field"><span class="label">{digits}-digit code</span><Input name="code" required inputmode="numeric" autocomplete="one-time-code" pattern={`[0-9]{${digits}}`} minlength={digits} maxlength={digits} placeholder={'0'.repeat(digits)} class="text-center font-mono text-lg tracking-[0.3em]" bind:value={code} oninput={()=>code=code.replace(/\D/g,'').slice(0,digits)}/></label>
   {/if}
   {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
   <Button type="submit" disabled={busy||(step==='code'&&code.length!==digits)}>{busy?'Checking…':step==='code'?'Sign in':'Continue'}</Button>
   {#if step==='code'}<div class="flex items-center justify-between gap-2"><Button type="button" variant="ghost" size="sm" onclick={back}><ArrowLeft data-icon="inline-start"/>Back</Button><Button type="button" variant="ghost" size="sm" disabled={busy} onclick={resend}>Send a new code</Button></div>{/if}
  </form>
 </main>
{:else}
 <div class="min-h-dvh">
  <header class="sticky top-0 z-20 flex h-14 items-center gap-3 border-b bg-white/95 px-4 backdrop-blur dark:bg-background/95">
   <span class="grid size-8 place-items-center rounded-md bg-black text-white"><Crown class="size-4"/></span><span class="font-semibold">AnnexOne Master</span>
   <span class="label ml-auto hidden truncate text-sm sm:inline">{store.user.name} · {store.user.email}</span>
   <ThemeSwitch class="ml-auto sm:ml-0"/>
   <Button variant="outline" size="sm" onclick={logout}><LogOut data-icon="inline-start"/>Sign out</Button>
  </header>
  <main class="mx-auto grid max-w-7xl gap-4 p-4 sm:p-6">
   <Tabs.Root value={page} onValueChange={v=>go(v==='console'?'/':`/${v}`)} class="grid gap-4">
    <Tabs.List variant="line" class="no-scrollbar h-auto w-full justify-start gap-1 overflow-x-auto overflow-y-hidden border-b bg-transparent p-0" aria-label="Master console">
     {#each pages as [value,label,Icon] (value)}<Tabs.Trigger {value} class="flex-none shrink-0 px-3 py-2 text-sm font-medium"><Icon class="size-4"/>{label}</Tabs.Trigger>{/each}
    </Tabs.List>
    <Tabs.Content value="console">{#if page==='console'}<RootConsole {store} devices=""/>{/if}</Tabs.Content>
    <Tabs.Content value="data">{#if page==='data'}<RootData {store}/>{/if}</Tabs.Content>
    <Tabs.Content value="backups">{#if page==='backups'}<Backups {store}/>{/if}</Tabs.Content>
   </Tabs.Root>
  </main>
 </div>
{/if}
