<script lang="ts">
 import { onMount } from 'svelte';
 import { LogOut, ShieldCheck, Mail } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import type { Device } from '$lib/types';
 // The browsers signed in to your account. Once one is your main device (a code sent to your email makes it
 // so), only it signs out the others and changes the password; any device can sign itself out.
 let {store, logout}:{store:WorkspaceStore;logout:()=>void}=$props();
 let error=$state('');let busy=$state('');let codeSent=$state(false);let code=$state('');
 let d=$derived(store.devices);
 let canRemove=$derived(!d?.mainSet||d.thisIsMain);
 onMount(()=>{store.loadDevices().catch(e=>error=(e as Error).message)});
 const when=(at:string)=>at&&!at.startsWith('0001')?new Intl.DateTimeFormat('en-IN',{day:'2-digit',month:'short',hour:'2-digit',minute:'2-digit'}).format(new Date(at)):'—';
 async function act(name:string,call:()=>Promise<{message:string}>){busy=name;error='';try{toast.success((await call()).message);return true}catch(e){error=(e as Error).message;return false}finally{busy=''}}
 const remove=(x:Device)=>x.current?logout():act(x.id,()=>store.removeDevice(x.id));
 async function sendCode(){if(await act('code',()=>store.mainDeviceCode()))codeSent=true}
 async function confirm(e:SubmitEvent){e.preventDefault();if(await act('main',()=>store.setMainDevice(code.trim()))){codeSent=false;code=''}}
</script>
<h2 class="mb-1 font-semibold">Signed-in devices</h2>
<p class="label mb-4">Browsers and phones signed in to your account. Sign out one you do not know, then change your password.</p>
{#if error}<p class="text-destructive mb-3" role="alert">{error}</p>{/if}
{#if d}
 <ul class="grid gap-2">{#each d.devices as x (x.id)}<li class="flex flex-wrap items-center justify-between gap-3 rounded-md border px-3 py-2.5">
  <div class="min-w-0"><div class="flex flex-wrap items-center gap-2 font-medium">{x.name}{#if x.current}<span class="rounded bg-muted px-1.5 py-0.5 text-xs">This device</span>{/if}{#if x.main}<span class="rounded bg-black px-1.5 py-0.5 text-xs text-white">Main device</span>{/if}</div>
   <div class="label">{x.ip||'Unknown address'} · signed in {when(x.signedInAt)} · last active {when(x.lastSeen)}</div></div>
  <Button variant="outline" size="sm" disabled={!!busy||(!x.current&&!canRemove)} title={!x.current&&!canRemove?'Only your main device can sign out other devices':''} onclick={()=>remove(x)}><LogOut data-icon="inline-start"/>Sign out</Button>
 </li>{:else}<li class="label">No devices.</li>{/each}</ul>
 <section class="mt-6 grid max-w-md gap-2 border-t pt-4">
  <h3 class="flex items-center gap-2 font-medium"><ShieldCheck class="size-4"/>Main device</h3>
  {#if d.thisIsMain}<p class="label">This is your main device. Only it can sign out your other devices and change your password. To make another device main, ask for a code from that device.</p>
  {:else}<p class="label">{d.mainSet?'Another device is your main device, so this one can only sign itself out. If you lost the main device, make this one main with a code sent to':'Make this your main device: then only it can sign out your other devices and change your password. It takes a code sent to'} {d.email}.</p>
   {#if !codeSent}<Button variant="outline" class="justify-self-start" disabled={!!busy} onclick={sendCode}><Mail data-icon="inline-start"/>{busy==='code'?'Sending…':'Email me a code'}</Button>
   {:else}<form class="flex flex-wrap items-end gap-2" onsubmit={confirm}>
    <label class="grid gap-1.5"><span class="label">6-digit code</span><Input bind:value={code} required inputmode="numeric" pattern={'[0-9]{6}'} maxlength={6} autocomplete="one-time-code" class="w-36"/></label>
    <Button type="submit" disabled={!!busy}>{busy==='main'?'Checking…':'Make this my main device'}</Button><Button type="button" variant="ghost" onclick={sendCode} disabled={!!busy}>Send again</Button>
   </form>{/if}
  {/if}
 </section>
{:else if !error}<p class="label">Loading devices…</p>{/if}
