<script lang="ts">
 import { onMount } from 'svelte';
 import { LogOut, ShieldCheck, Mail, KeyRound, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import type { Device } from '$lib/types';
 // The browsers signed in to your account. Once one is your main device (a code sent to your email makes it
 // so), only it signs out the others and changes the password; any device can sign itself out.
 // M-Pin: a device saved with one signs in with it instead of the password, on that device alone, to the registered company; it
 // is set or changed from any company with the account's password only. The sign-in page of a saved device lists every company:
 // the others take their own M-Pin (Settings → Companies). Signing a device out from here removes its M-Pin too; a device signed
 // out on its own keeps it, and stays listed until it is removed.
 let {store, logout}:{store:WorkspaceStore;logout:()=>void}=$props();
 let error=$state('');let busy=$state('');let codeSent=$state(false);let code=$state('');
 let pinOpen=$state(false);let pin=$state({password:'',pin:'',confirm:''});
 let d=$derived(store.devices);
 let canRemove=$derived(!d?.mainSet||d.thisIsMain);
 onMount(()=>{store.loadDevices().catch(e=>error=(e as Error).message)});
 const when=(at:string)=>at&&!at.startsWith('0001')?new Intl.DateTimeFormat('en-IN',{day:'2-digit',month:'short',hour:'2-digit',minute:'2-digit'}).format(new Date(at)):'—';
 async function act(name:string,call:()=>Promise<{message:string}>){busy=name;error='';try{toast.success((await call()).message);return true}catch(e){error=(e as Error).message;return false}finally{busy=''}}
 const remove=(x:Device)=>x.current?logout():act(x.id,()=>store.removeDevice(x.id));
 function removePin(id:string){void act(`pin-${id}`,()=>store.removePin(id))}
 async function sendCode(){if(await act('code',()=>store.mainDeviceCode()))codeSent=true}
 async function confirm(e:SubmitEvent){e.preventDefault();if(await act('main',()=>store.setMainDevice(code.trim()))){codeSent=false;code=''}}
 async function savePin(e:SubmitEvent){e.preventDefault();if(pin.pin!==pin.confirm){error='The two M-Pins do not match.';return}
  if(await act('pin',()=>store.setPin(pin.pin,pin.password))){pinOpen=false;pin={password:'',pin:'',confirm:''}}}
 let thisDevice=$derived(d?.devices.find(x=>x.current));
 // This device's M-Pin, for the registered company, which Set M-Pin saves or changes from any company.
 let home=$derived(store.firms.find(f=>f.main));
 let thisPin=$derived(thisDevice?.pins?.find(p=>!home||p.companyId===home.id)??thisDevice?.pins?.[0]);
 let companyName=$derived(d?.company||home?.name||store.company.name);
</script>
<h2 class="mb-1 font-semibold">Signed-in devices</h2>
<p class="label mb-4">Browsers and phones signed in to your account. Sign out one you do not know, then change your password.</p>
{#if error}<p class="text-destructive mb-3" role="alert">{error}</p>{/if}
{#if d}
 <ul class="grid gap-2">{#each d.devices as x (x.id||x.pins?.[0]?.id)}{@const pins=x.pins??[]}<li class="grid gap-2 rounded-lg border px-3 py-3">
  <div class="flex flex-wrap items-center justify-between gap-3">
   <div class="min-w-0 flex-1"><div class="flex flex-wrap items-center gap-2 font-medium">{x.name}{#if x.current}<span class="rounded bg-muted px-1.5 py-0.5 text-xs">This device</span>{/if}{#if x.main}<span class="rounded bg-black px-1.5 py-0.5 text-xs text-white">Main device</span>{/if}</div>
    <div class="label">{x.ip||'Unknown address'} · {x.signedOut?`signed out · M-Pin saved ${when(x.signedInAt)} · last used ${when(x.lastSeen)}`:`signed in ${when(x.signedInAt)} · last active ${when(x.lastSeen)}`}</div></div>
   {#if !x.signedOut}<Button variant="outline" size="sm" disabled={!!busy||(!x.current&&!canRemove)} title={!x.current&&!canRemove?'Only your main device can sign out other devices':!x.current&&pins.length?'Its M-Pins are removed too':''} onclick={()=>remove(x)}><LogOut data-icon="inline-start"/>Sign out</Button>{/if}
  </div>
  {#if pins.length}<div class="flex flex-wrap gap-1.5">{#each pins as p (p.id)}<span class="inline-flex items-center gap-1 rounded-full border py-0.5 pr-0.5 pl-2 text-xs"><KeyRound class="size-3"/>M-Pin · {p.company}<Button variant="ghost" size="icon-sm" class="size-6 rounded-full" aria-label={`Remove the M-Pin of ${p.company} on ${x.name}`} title={!x.current&&!canRemove?'Only your main device can remove the M-Pin of another device':`${p.company} then signs in on this device with the password only`} disabled={!!busy||(!x.current&&!canRemove)} onclick={()=>removePin(p.id)}>{#if busy===`pin-${p.id}`}…{:else}<Trash2 class="size-3"/>{/if}</Button></span>{/each}</div>{/if}
 </li>{:else}<li class="label">No devices.</li>{/each}</ul>
 <section class="mt-6 grid max-w-md gap-2 border-t pt-4">
  <h3 class="flex items-center gap-2 font-medium"><KeyRound class="size-4"/>M-Pin of this device</h3>
  {#if !d.canPin}<p class="label">Sign out and in again on this device to save an M-Pin here.</p>
  {:else if d.thisPin&&!pinOpen}
   <p class="label">This device is saved: its sign-in page asks for an M-Pin instead of the password. This device’s M-Pin signs in to {companyName}; your other companies are listed there too and take their own M-Pin. It works on this device only. Five wrong tries remove it.</p>
   <div class="flex flex-wrap gap-2"><Button variant="outline" disabled={!!busy} onclick={()=>{pinOpen=true;error=''}}><KeyRound data-icon="inline-start"/>Change M-Pin</Button>{#if thisPin}{@const id=thisPin.id}<Button variant="ghost" disabled={!!busy} onclick={()=>removePin(id)}><Trash2 data-icon="inline-start"/>{busy===`pin-${id}`?'Removing…':'Remove M-Pin'}</Button>{/if}</div>
  {:else if !pinOpen}
   <p class="label">Save this device with a 4 to 6 digit M-Pin, and sign in here with it instead of the password: it opens {companyName}, and the sign-in page lists your other companies with their own M-Pin. It works on this device only, so set one on each phone or computer you use.</p>
   <Button variant="outline" class="justify-self-start" disabled={!!busy} onclick={()=>{pinOpen=true;error=''}}><KeyRound data-icon="inline-start"/>Set M-Pin</Button>
  {:else}
   <form class="grid gap-3" onsubmit={savePin}>
    <p class="label">Only your account’s password is needed{d.thisPin?', not the old M-Pin':''}.</p>
    <label class="grid gap-1.5"><span class="label">Your account’s password</span><Input type="password" bind:value={pin.password} required maxlength={72} autocomplete="current-password"/></label>
    <div class="grid grid-cols-2 gap-3">
     <label class="grid gap-1.5"><span class="label">New M-Pin (4–6 digits)</span><Input type="password" bind:value={pin.pin} required inputmode="numeric" pattern={'[0-9]{4,6}'} minlength={4} maxlength={6} autocomplete="off" class="text-center tracking-[0.4em]"/></label>
     <label class="grid gap-1.5"><span class="label">Confirm M-Pin</span><Input type="password" bind:value={pin.confirm} required inputmode="numeric" pattern={'[0-9]{4,6}'} minlength={4} maxlength={6} autocomplete="off" class="text-center tracking-[0.4em]"/></label>
    </div>
    <p class="label">Not a run like 1111 or 1234.</p>
    <div class="flex flex-wrap gap-2"><Button type="submit" disabled={!!busy}>{busy==='pin'?'Saving…':'Save M-Pin'}</Button><Button type="button" variant="ghost" disabled={!!busy} onclick={()=>{pinOpen=false;pin={password:'',pin:'',confirm:''}}}>Cancel</Button></div>
   </form>
  {/if}
 </section>
 <section class="mt-6 grid max-w-md gap-2 border-t pt-4">
  <h3 class="flex items-center gap-2 font-medium"><ShieldCheck class="size-4"/>Main device</h3>
  {#if d.thisIsMain}<p class="label">This is your main device. Only it can sign out your other devices, remove their M-Pins and change your password. To make another device main, ask for a code from that device.</p>
  {:else}<p class="label">{d.mainSet?'Another device is your main device, so this one can only sign itself out. If you lost the main device, make this one main with a code sent to':'Make this your main device: then only it can sign out your other devices and change your password. It takes a code sent to'} {d.email}.</p>
   {#if !codeSent}<Button variant="outline" class="justify-self-start" disabled={!!busy} onclick={sendCode}><Mail data-icon="inline-start"/>{busy==='code'?'Sending…':'Email me a code'}</Button>
   {:else}<form class="flex flex-wrap items-end gap-2" onsubmit={confirm}>
    <label class="grid gap-1.5"><span class="label">6-digit code</span><Input bind:value={code} required inputmode="numeric" pattern={'[0-9]{6}'} maxlength={6} autocomplete="one-time-code" class="w-36"/></label>
    <Button type="submit" disabled={!!busy}>{busy==='main'?'Checking…':'Make this my main device'}</Button><Button type="button" variant="ghost" onclick={sendCode} disabled={!!busy}>Send again</Button>
   </form>{/if}
  {/if}
 </section>
{:else if !error}<p class="label">Loading devices…</p>{/if}
