<script lang="ts">
 import { onMount } from 'svelte';
 import { LogOut, ShieldCheck, Mail, KeyRound, Trash2, Building2, Plus, ShieldAlert, ArrowRightLeft } from '@lucide/svelte';
 import { api, sessionEnded, type Reply } from '$lib/api';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { route, go } from '$lib/router.svelte';
 import { keyReady, pinProblem } from '$lib/devicekey';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import type { Device } from '$lib/types';
 // The browsers signed in to your account. Once one is your main device (a code sent to your email makes it
 // so), only it signs out the others and changes the password; any device can sign itself out.
 // M-Pins are set here and nowhere else: each company of the account may be added to this device with a 6-digit M-Pin of its own
 // (all of them, or only the ones this device needs), each from inside itself: the company worked in adds or changes its own, and
 // another is switched to first (with the account's password while it has no M-Pin here). It signs in to that company on this device
 // and opens it on every switch. Adding or changing one takes only the account's password; it is tied to this browser's device key.
 // Signing a device out from here removes its M-Pins too; a device signed out on its own keeps them, and stays listed until they are removed.
 let {store, logout}:{store:WorkspaceStore;logout:()=>void}=$props();
 let error=$state('');let busy=$state('');let codeSent=$state(false);let code=$state('');
 let d=$derived(store.devices);
 let canRemove=$derived(!d?.mainSet||d.thisIsMain);
 onMount(()=>{store.loadDevices().catch(e=>error=(e as Error).message)});
 const when=(at?:string)=>at&&!at.startsWith('0001')?new Intl.DateTimeFormat('en-IN',{day:'2-digit',month:'short',hour:'2-digit',minute:'2-digit'}).format(new Date(at)):'—';
 // An M-Pin expires 60 days after it was set (sooner when unused for 90): the days it has left, and its last week is a warning.
 const daysLeft=(at?:string)=>at&&!at.startsWith('0001')?Math.ceil((Date.parse(at)-Date.now())/86400000):null;
 const expiryText=(at?:string)=>{const n=daysLeft(at);if(n===null)return '';const day=new Intl.DateTimeFormat('en-IN',{day:'2-digit',month:'short',year:'numeric'}).format(new Date(at!));return n<=0?`expires today (${day})`:n===1?`expires tomorrow (${day})`:`expires in ${n} days (${day})`};
 async function act(name:string,call:()=>Promise<{message:string}>){busy=name;error='';try{toast.success((await call()).message);return true}catch(e){error=(e as Error).message;return false}finally{busy=''}}
 const remove=(x:Device)=>x.current?logout():act(x.id,()=>store.removeDevice(x.id));
 function removePin(id:string){void act(`pin-${id}`,()=>store.removePin(id))}
 // Every device at once: others only (this one stays), or this one too, which then goes to sign-in. Computers running AnnexOne
 // Desktop with this account sign out too, and other devices lose their M-Pins. The main device alone may, once there is one.
 let everywhere=$state<null|'others'|'all'>(null);
 let otherCount=$derived((d?.devices??[]).filter(x=>!x.current&&!x.signedOut).length);
 async function signOutAll(keepThis:boolean){busy='all';error='';try{const r=await api<Reply<{signedOut:number;keptThis:boolean}>>('/devices/sign-out-all','POST',{keepThis});toast.success(r.message);everywhere=null;if(!keepThis){sessionEnded();return}await store.loadDevices()}catch(e){error=(e as Error).message}finally{busy=''}}
 async function sendCode(){if(await act('code',()=>store.mainDeviceCode()))codeSent=true}
 async function confirm(e:SubmitEvent){e.preventDefault();if(await act('main',()=>store.setMainDevice(code.trim()))){codeSent=false;code=''}}
 // The M-Pin form, for the company worked in: the account's password and the new M-Pin twice.
 let form=$state<{open:boolean;password:string;pin:string;again:string;error:string}>({open:false,password:'',pin:'',again:'',error:''});
 let places=$derived(d?.companies??[]);
 let here=$derived(store.company.id);
 let herePlace=$derived(places.find(p=>p.id===here));
 const openForm=()=>{form={open:true,password:'',pin:'',again:'',error:''};error=''};
 const closeForm=()=>{form={open:false,password:'',pin:'',again:'',error:''}};
 // ?add=<company>: a switch into a company not on this device (or Settings → Companies) sent you here to add it.
 $effect(()=>{const id=route.query.get('add');if(id&&id===here&&places.some(p=>p.id===id)){openForm();go('/settings?tab=devices',true)}});
 async function switchTo(id:string){try{await store.switchFirm(id)}catch(err){error=(err as Error).message}}
 async function savePin(e:SubmitEvent){e.preventDefault();form.error='';
  const problem=pinProblem(form.pin);if(problem){form.error=problem;return}
  if(form.pin!==form.again){form.error='The two M-Pins do not match.';return}
  busy='pin';try{toast.success((await store.setPin([here],form.pin,form.password)).message);closeForm()}catch(err){form.error=(err as Error).message}finally{busy=''}}
</script>
{#if error}<p class="text-destructive mb-3" role="alert">{error}</p>{/if}
{#if d}
 <section class="mb-6 grid gap-3 rounded-2xl border p-3 sm:p-4">
  <div><h3 class="flex items-center gap-2 font-medium"><KeyRound class="size-4"/>M-Pins on this device</h3>
   <p class="label mt-1">Each company is added to this device from inside itself, with a 6-digit M-Pin of its own: add the company you are working in here, and switch to another (with your account’s password while it is not on this device) to add that one. This device then signs in to it with that M-Pin instead of the password, and every switch to it asks for the M-Pin. It works on this device only and is tied to this browser’s own key. Adding or changing one takes only your account’s password. Five wrong tries remove it; each expires 60 days after it is set (or after 90 days unused), so change it before then with new digits; your email hears of each one saved.</p></div>
  {#if !keyReady()}<p class="text-destructive">This browser cannot keep a device key here: open the app over HTTPS to use M-Pins.</p>
  {:else if !d.canPin}<p class="label">Sign out and in again on this device to add M-Pins here.</p>
  {:else}
   <ul class="grid gap-2">{#each places as p (p.id)}<li class="flex flex-wrap items-center gap-3 rounded-md border px-3 py-2">
    <Building2 class="text-muted-foreground size-5 shrink-0"/>
    <div class="min-w-48 flex-1"><div class="truncate font-medium">{p.name}{p.main?' · registered first':''}{#if p.id===here}<span class="ml-1.5 rounded bg-muted px-1.5 py-0.5 text-xs font-normal">Working in it</span>{/if}</div>
     <div class="label">{#if p.pin}{const left=$derived(daysLeft(p.pin.expiresAt))}M-Pin saved {when(p.pin.savedAt)} · last used {when(p.pin.usedAt)}{#if left!==null} · <span class={left<=7?'font-medium text-amber-700':''}>{expiryText(p.pin.expiresAt)}{left<=7?`: ${p.id===here?'change it now':'switch to it to change it'}`:''}</span>{/if}{:else}Not on this device: it opens with your account’s password{p.id===here?'':' until you add it from inside it'}{/if}</div></div>
    <div class="flex flex-wrap gap-1.5">
     {#if p.id===here}<Button size="sm" variant={p.pin?'ghost':'outline'} disabled={!!busy} onclick={openForm}>{#if p.pin}<KeyRound data-icon="inline-start"/>Change M-Pin{:else}<Plus data-icon="inline-start"/>Add with M-Pin{/if}</Button>
     {:else}<Button size="sm" variant="ghost" disabled={!!busy} title={`A company is added to this device from inside it: switch to ${p.name}, then ${p.pin?'change':'add'} its M-Pin here`} onclick={()=>switchTo(p.id)}><ArrowRightLeft data-icon="inline-start"/>Switch to {p.pin?'change':'add'} it</Button>{/if}
     {#if p.pin}{const id=$derived(p.pin.id)}<Button size="sm" variant="ghost" disabled={!!busy} title={`${p.name} then opens on this device ${p.main?'with the password only':'only once it is added again'}`} onclick={()=>removePin(id)}><Trash2 data-icon="inline-start"/>{busy===`pin-${id}`?'Removing…':'Remove'}</Button>{/if}
    </div>
   </li>{/each}</ul>
   {#if form.open&&herePlace}
    <form class="grid gap-3 border-t pt-3" onsubmit={savePin}>
     <p class="text-sm font-medium">{herePlace.pin?'Change the M-Pin of':'Add'} {herePlace.name} {herePlace.pin?'on':'to'} this device</p>
     <label class="grid gap-1.5 sm:max-w-sm"><span class="label">Your account’s password</span><Input type="password" bind:value={form.password} required maxlength={72} autocomplete="current-password"/></label>
     <div class="grid grid-cols-2 gap-3 sm:max-w-sm">
      <label class="grid gap-1.5"><span class="label">New M-Pin (6 digits)</span><Input type="password" bind:value={form.pin} required inputmode="numeric" pattern={'[0-9]{6}'} minlength={6} maxlength={6} autocomplete="off" class="text-center tracking-[0.4em]"/></label>
      <label class="grid gap-1.5"><span class="label">Confirm it</span><Input type="password" bind:value={form.again} required inputmode="numeric" pattern={'[0-9]{6}'} minlength={6} maxlength={6} autocomplete="off" class="text-center tracking-[0.4em]"/></label>
     </div>
     <p class="label">Only your account’s password is needed, not the old M-Pin. Not a run like 123456, a repeat like 121212, or one of the most guessed.</p>
     {#if form.error}<p class="text-destructive" role="alert">{form.error}</p>{/if}
     <div class="flex flex-wrap gap-2"><Button type="submit" disabled={!!busy}>{busy==='pin'?'Saving…':'Save M-Pin'}</Button><Button type="button" variant="ghost" disabled={!!busy} onclick={closeForm}>Cancel</Button></div>
    </form>
   {/if}
  {/if}
 </section>
 <h2 class="mb-1 font-semibold">Signed-in devices</h2>
 <p class="label mb-4">Browsers and phones signed in to your account. Sign out one you do not know, then change your password.</p>
 <ul class="grid gap-2">{#each d.devices as x (x.id||x.pins?.[0]?.id)}{const pins=$derived(x.pins??[])}<li class="grid gap-2 rounded-2xl border px-3 py-3">
  <div class="flex flex-wrap items-center justify-between gap-3">
   <div class="min-w-0 flex-1"><div class="flex flex-wrap items-center gap-2 font-medium">{x.name}{#if x.current}<span class="rounded bg-muted px-1.5 py-0.5 text-xs">This device</span>{/if}{#if x.main}<span class="rounded bg-black px-1.5 py-0.5 text-xs text-white">Main device</span>{/if}</div>
    <div class="label">{x.ip||'Unknown address'} · {x.signedOut?`signed out · M-Pin saved ${when(x.signedInAt)} · last used ${when(x.lastSeen)}`:`signed in ${when(x.signedInAt)} · last active ${when(x.lastSeen)}`}</div></div>
   {#if !x.signedOut}<Button variant="outline" size="sm" disabled={!!busy||(!x.current&&!canRemove)} title={!x.current&&!canRemove?'Only your main device can sign out other devices':!x.current&&pins.length?'Its M-Pins are removed too':''} onclick={()=>remove(x)}><LogOut data-icon="inline-start"/>Sign out</Button>{/if}
  </div>
  {#if pins.length}<div class="flex flex-wrap gap-1.5">{#each pins as p (p.id)}<span class="inline-flex items-center gap-1 rounded-full border py-0.5 pr-0.5 pl-2 text-xs"><KeyRound class="size-3"/>M-Pin · {p.company}<Button variant="ghost" size="icon-sm" class="size-6 rounded-full" aria-label={`Remove the M-Pin of ${p.company} on ${x.name}`} title={!x.current&&!canRemove?'Only your main device can remove the M-Pin of another device':`${p.company} then no longer opens with an M-Pin on ${x.name}`} disabled={!!busy||(!x.current&&!canRemove)} onclick={()=>removePin(p.id)}>{#if busy===`pin-${p.id}`}…{:else}<Trash2 class="size-3"/>{/if}</Button></span>{/each}</div>{/if}
 </li>{:else}<li class="label">No devices.</li>{/each}</ul>
 <section class="mt-6 grid max-w-xl gap-2 rounded-2xl border border-red-200 p-3 sm:p-4">
  <h3 class="flex items-center gap-2 font-medium"><ShieldAlert class="size-4"/>Sign out of all devices</h3>
  <p class="label">Lost a phone, or see a device you do not know? Sign out every browser and phone at once, with the computers running AnnexOne Desktop on your account. The other devices’ M-Pins are removed, so none signs straight back in, and your email hears of it. Then change your password.</p>
  {#if !canRemove}<p class="label text-destructive">Only your main device can sign out your other devices.</p>
  {:else if everywhere}<div class="grid gap-2 rounded-md bg-muted p-3"><p class="text-sm font-medium">{everywhere==='all'?'Sign out of every device, this one too?':otherCount?`Sign out of ${otherCount} other device${otherCount===1?'':'s'}?`:'No other browser is signed in. Sign out AnnexOne Desktop computers and remove other devices’ M-Pins?'}</p><p class="label">{everywhere==='all'?'You go to the sign-in page here too.':'This device stays signed in.'}</p><div class="flex flex-wrap gap-2"><Button variant="destructive" size="sm" disabled={!!busy} onclick={()=>signOutAll(everywhere==='others')}>{busy==='all'?'Signing out…':'Yes, sign out'}</Button><Button variant="ghost" size="sm" disabled={!!busy} onclick={()=>everywhere=null}>Cancel</Button></div></div>
  {:else}<div class="flex flex-wrap gap-2"><Button variant="outline" disabled={!!busy} onclick={()=>everywhere='others'}><LogOut data-icon="inline-start"/>Sign out all other devices</Button><Button variant="destructive" disabled={!!busy} onclick={()=>everywhere='all'}><LogOut data-icon="inline-start"/>Sign out everywhere</Button></div>{/if}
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
