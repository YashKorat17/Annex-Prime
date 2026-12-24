<script lang="ts">
 import SettingToggle from './SettingToggle.svelte';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import * as RadioGroup from '$lib/components/ui/radio-group';
 import { EyeOff, KeyRound, Monitor, ShieldCheck } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Badge } from '$lib/components/ui/badge';
 import * as Card from '$lib/components/ui/card';
 import { api, type Reply } from '$lib/api';
 import { dateLabel, type Firm } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Settings → Companies, the owner's (settings.rs):
 //  - Company passwords: each company added to the account may have its own password, so the account's email with it signs in
 //    straight to that company. The registered company opens with the account's password.
 //  - Privacy of the company worked in: private, it is off the company switch of the others and has no M-Pin; it opens only with
 //    its password. It opens on any device, one at a time; only on selected devices (picked from those that signed in to it
 //    lately, each may stay signed in); or only on this device. Each change takes the account's password.
 let { store }: { store: WorkspaceStore } = $props();
 type Mode = 'any' | 'selected' | 'this';
 type Privacy = { private: boolean; password: boolean; mode: Mode; selected: string[]; devices: { ref: string; name: string; at: string; current: boolean; blocked?: boolean }[] };
 let here = $derived(store.company);
 let main = $derived(!!store.firms.find(f => f.id === here.id)?.main);
 let privacy = $state<Privacy | null>(null);
 let loadError = $state('');
 async function load() { loadError = ''; try { privacy = (await api<Reply<Privacy>>(`/firms/${here.id}/privacy`)).data; form.private = privacy.private; form.mode = privacy.mode; form.selected = [...privacy.selected]; } catch (e) { loadError = (e as Error).message; } }
 $effect(() => { void here.id; void load(); });
 let form = $state({ private: false, mode: 'any' as Mode, selected: [] as string[], account: '', busy: false, error: '' });
 const same = (a: string[], b: string[]) => a.length === b.length && a.every(x => b.includes(x));
 let changed = $derived(!!privacy && (form.private !== privacy.private || (form.private && (form.mode !== privacy.mode || (form.mode === 'selected' && !same(form.selected, privacy.selected))))));
 const pickDevice = (ref: string, on: boolean) => { form.selected = on ? [...new Set([...form.selected, ref])] : form.selected.filter(x => x !== ref); };
 async function savePrivacy(e: SubmitEvent) {
  e.preventDefault(); form.error = '';
  if (form.private && form.mode === 'selected' && !form.selected.length) { form.error = 'Select at least one device.'; return; }
  form.busy = true;
  try {
   const r = await api<Reply<{ privacy: Privacy; firms: Firm[] }>>(`/firms/${here.id}/privacy`, 'POST', { account: form.account, private: form.private, mode: form.private ? form.mode : 'any', selected: form.private && form.mode === 'selected' ? form.selected : [] });
   privacy = r.data.privacy; store.firms = r.data.firms; form.account = ''; toast.success(r.message);
  } catch (err) { form.error = (err as Error).message; } finally { form.busy = false; }
 }
 // A company's own password: set, changed, or taken away (a private one keeps it).
 // A private company worked in from outside also takes a code: the first save emails it to the owner (sent), the second carries it.
 let pw = $state({ id: '', account: '', password: '', confirm: '', code: '', sent: '', busy: false, error: '' });
 const openPw = (id: string) => { pw = { id, account: '', password: '', confirm: '', code: '', sent: '', busy: false, error: '' }; };
 async function savePassword(e: SubmitEvent, remove = false) {
  e.preventDefault(); pw.error = '';
  if (!remove && pw.password !== pw.confirm) { pw.error = 'The two passwords do not match.'; return; }
  pw.busy = true;
  try {
   const r = await api<Reply<{ firms: Firm[]; codeNeeded?: boolean }>>(`/firms/${pw.id}/password`, 'POST', { account: pw.account, password: remove ? '' : pw.password, code: pw.code.trim() });
   if (r.data.codeNeeded) { pw.sent = r.message; return; }
   store.firms = r.data.firms; toast.success(r.message); if (pw.id === here.id) void load(); openPw('');
  } catch (err) { pw.error = (err as Error).message; } finally { pw.busy = false; }
 }
 let unblockRef = $state('');
 let unblockPw = $state('');
 let unblockBusy = $state(false);
 async function unblockDevice(ref: string) {
  if (!unblockPw) { unblockRef = ref; return; }
  unblockBusy = true;
  try {
   const r = await api<Reply<{ privacy: Privacy }>>(`/firms/${here.id}/unblock`, 'POST', { account: unblockPw, ref });
   privacy = r.data.privacy; form.selected = [...privacy.selected]; unblockRef = ''; unblockPw = ''; toast.success(r.message);
  } catch (err) { toast.error((err as Error).message); } finally { unblockBusy = false; }
 }
 let firms = $derived(store.firms.filter(f => !f.main));
</script>

<Card.Root>
 <Card.Header>
  <Card.Title class="flex items-center gap-2"><KeyRound class="size-4"/>Company passwords</Card.Title>
  <Card.Description>Give a company its own password: your email with it signs in straight to that company. The company you registered opens with your account’s password. No two of your passwords can be the same.</Card.Description>
 </Card.Header>
 <Card.Content class="grid gap-2">
  {#each firms as f (f.id)}<div class="grid gap-3 rounded-md border px-3 py-2">
   <div class="flex flex-wrap items-center gap-2"><span class="min-w-40 flex-1 truncate font-medium" translate="no">{f.name}</span>
    {#if f.private}<Badge variant="secondary"><EyeOff/>Private</Badge>{/if}
    <Badge variant={f.password ? 'default' : 'outline'}>{f.password ? 'Own password' : 'No password of its own'}</Badge>
    {#if pw.id !== f.id}<Button size="sm" variant="outline" onclick={() => openPw(f.id)}>{f.password ? 'Change password' : 'Set a password'}</Button>{/if}
   </div>
   {#if pw.id === f.id}<form class="grid gap-3 rounded-md bg-muted/40 p-3" onsubmit={e => savePassword(e)}>
    <fieldset class="grid gap-3 sm:grid-cols-3" disabled={pw.busy}>
     <label class="grid gap-1.5"><span class="label">Your account’s password</span><Input type="password" required maxlength={72} autocomplete="current-password" bind:value={pw.account}/></label>
     <label class="grid gap-1.5"><span class="label">New password of {f.name}</span><Input type="password" required minlength={8} maxlength={72} autocomplete="new-password" bind:value={pw.password}/></label>
     <label class="grid gap-1.5"><span class="label">The same again</span><Input type="password" required minlength={8} maxlength={72} autocomplete="new-password" bind:value={pw.confirm}/></label>
     {#if pw.sent}<label class="grid gap-1.5"><span class="label">Code from your email</span><Input required inputmode="numeric" autocomplete="one-time-code" pattern="[0-9]{6}" maxlength={6} title="The 6 digits we emailed you" bind:value={pw.code}/></label><p class="label self-end sm:col-span-2">{pw.sent}</p>{/if}
    </fieldset>
    {#if pw.error}<p class="text-destructive text-sm" role="alert">{pw.error}</p>{/if}
    <div class="flex flex-wrap gap-2"><Button type="submit" size="sm" disabled={pw.busy}>{pw.busy ? 'Saving…' : 'Save password'}</Button>
     <Button type="button" size="sm" variant="ghost" onclick={() => openPw('')}>Cancel</Button></div>
    <p class="label">A changed password signs {f.name} out on your other devices.</p>
   </form>{/if}
  </div>
  {:else}<p class="label">Register another company below to give it a password of its own.</p>{/each}
 </Card.Content>
</Card.Root>

<Card.Root>
 <Card.Header>
  <Card.Title class="flex items-center gap-2"><ShieldCheck class="size-4"/><span>Privacy of <span translate="no">{here.name}</span></span></Card.Title>
  <Card.Description>A private company is left off the company switch of your other companies and has no M-Pin. It opens only by signing in with its own password{main ? ' (for this one, your account’s)' : ''}. Choose where: any device one at a time, only the devices you select, or only this device.</Card.Description>
 </Card.Header>
 <Card.Content>
  {#if loadError}<p class="text-destructive text-sm" role="alert">{loadError} <Button variant="link" size="sm" class="h-auto p-0 text-current underline" onclick={load}>Try again</Button></p>
  {:else if !privacy}<p class="label">Loading…</p>
  {:else}<form class="grid gap-4" onsubmit={savePrivacy}>
   <fieldset class="grid gap-4" disabled={form.busy}>
    <SettingToggle class="rounded-md border p-3" bind:checked={form.private} disabled={!main && !privacy.password} hint={!main && !privacy.password ? 'Give it a password of its own first, under Company passwords.' : form.private ? 'Off the company switch and M-Pins; one device at a time.' : 'It shows on the company switch and can have M-Pins.'}><span class="font-medium">Private company</span></SettingToggle>
    {#if form.private}<RadioGroup.Root class="grid gap-2" bind:value={form.mode} aria-label="Devices it opens on">
     <span class="label">Opens on</span>
     {#each [{mode:'any' as Mode,title:'Any device, one at a time',text:'Signing in on another device signs the first one out.'},{mode:'selected' as Mode,title:'Selected devices',text:privacy.devices.length?'Only the devices you tick below. Each of them may stay signed in.':'No device has signed in to it lately to pick from.'},{mode:'this' as Mode,title:'Only this device',text:'The device you are using now. Every other one is refused, even with the right password.'}] as o (o.mode)}
      <label class={['grid cursor-pointer gap-0.5 rounded-md border px-3 py-2 has-[[data-state=checked]]:border-black has-[[data-state=checked]]:ring-1 has-[[data-state=checked]]:ring-black',o.mode==='selected'&&!privacy.devices.length&&'opacity-60']}>
       <span class="flex items-center gap-3"><RadioGroup.Item value={o.mode} disabled={o.mode==='selected'&&!privacy.devices.length}/><span class="font-medium">{o.title}</span></span>
       <span class="label pl-7">{o.text}</span>
      </label>
      {#if o.mode==='selected'&&form.mode==='selected'}<div class="grid gap-1.5 pl-7">
       {#each privacy.devices as d (d.ref)}<div class="grid gap-2 rounded-md border px-3 py-2">
        <label class="flex items-center gap-3"><Checkbox checked={form.selected.includes(d.ref)} onCheckedChange={on=>pickDevice(d.ref,on)}/><Monitor class="size-4 shrink-0 text-muted-foreground"/><span class="min-w-0 flex-1 truncate">{d.name}</span>{#if d.current}<Badge variant="secondary">This device</Badge>{/if}{#if d.blocked}<Badge variant="destructive">Blocked</Badge><Button type="button" size="sm" variant="outline" onclick={()=>unblockRef=unblockRef===d.ref?'':d.ref}>Unblock</Button>{/if}<span class="label shrink-0 max-sm:hidden">{dateLabel(d.at)}</span></label>
        {#if unblockRef===d.ref}<div class="flex flex-wrap items-center gap-2 pl-7"><Input type="password" class="h-8 max-w-56" placeholder="Account password to unblock" bind:value={unblockPw}/><Button type="button" size="sm" disabled={unblockBusy||!unblockPw} onclick={()=>unblockDevice(d.ref)}>{unblockBusy?'Unblocking…':'Confirm unblock'}</Button></div>{/if}
       </div>{/each}
       <p class="label">Unselected devices requesting sign-in appear on open tabs to Accept or Block. Selecting a blocked device and saving unblocks it too.</p>
      </div>{/if}
     {/each}
    </RadioGroup.Root>{/if}
    {#if changed}<label class="grid max-w-xs gap-1.5"><span class="label">Your account’s password</span><Input type="password" required maxlength={72} autocomplete="current-password" bind:value={form.account}/></label>{/if}
   </fieldset>
   {#if form.error}<p class="text-destructive text-sm" role="alert">{form.error}</p>{/if}
   {#if changed}<div><Button type="submit" disabled={form.busy}>{form.busy ? 'Saving…' : 'Save privacy'}</Button></div>{/if}
  </form>{/if}
 </Card.Content>
</Card.Root>
