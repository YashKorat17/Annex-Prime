<script lang="ts">
 import { EyeOff, KeyRound, Monitor, ShieldCheck } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Badge } from '$lib/components/ui/badge';
 import * as Card from '$lib/components/ui/card';
 import { api, type Reply } from '$lib/api';
 import { dateLabel, type Firm } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Settings → Companies, the owner's (privacy.go):
 //  - Company passwords: each company added to the account may have its own password, so the account's email with it signs in
 //    straight to that company. The registered company opens with the account's password.
 //  - Privacy of the company worked in: private, it is off the company switch of the others and has no M-Pin; it opens only with
 //    its password, on one device at a time, and may be held to one device it signed in on. Each change takes the account's password.
 let { store }: { store: WorkspaceStore } = $props();
 type Privacy = { private: boolean; password: boolean; onlyDevice?: string; devices: { ref: string; name: string; at: string; current: boolean }[] };
 let here = $derived(store.company);
 let main = $derived(!!store.firms.find(f => f.id === here.id)?.main);
 let privacy = $state<Privacy | null>(null);
 let loadError = $state('');
 async function load() { loadError = ''; try { privacy = (await api<Reply<Privacy>>(`/firms/${here.id}/privacy`)).data; form.private = privacy.private; form.only = privacy.onlyDevice ?? ''; } catch (e) { loadError = (e as Error).message; } }
 $effect(() => { void here.id; void load(); });
 let form = $state({ private: false, only: '', account: '', busy: false, error: '' });
 let changed = $derived(!!privacy && (form.private !== privacy.private || (form.private && form.only !== (privacy.onlyDevice ?? ''))));
 async function savePrivacy(e: SubmitEvent) {
  e.preventDefault(); form.error = ''; form.busy = true;
  try {
   const r = await api<Reply<{ privacy: Privacy; firms: Firm[] }>>(`/firms/${here.id}/privacy`, 'POST', { account: form.account, private: form.private, onlyDevice: form.private ? form.only : '' });
   privacy = r.data.privacy; store.firms = r.data.firms; form.account = ''; toast.success(r.message);
  } catch (err) { form.error = (err as Error).message; } finally { form.busy = false; }
 }
 // A company's own password: set, changed, or taken away (a private one keeps it).
 let pw = $state({ id: '', account: '', password: '', confirm: '', busy: false, error: '' });
 const openPw = (id: string) => { pw = { id, account: '', password: '', confirm: '', busy: false, error: '' }; };
 async function savePassword(e: SubmitEvent, remove = false) {
  e.preventDefault(); pw.error = '';
  if (!remove && pw.password !== pw.confirm) { pw.error = 'The two passwords do not match.'; return; }
  pw.busy = true;
  try {
   const r = await api<Reply<{ firms: Firm[] }>>(`/firms/${pw.id}/password`, 'POST', { account: pw.account, password: remove ? '' : pw.password });
   store.firms = r.data.firms; toast.success(r.message); if (pw.id === here.id) void load(); openPw('');
  } catch (err) { pw.error = (err as Error).message; } finally { pw.busy = false; }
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
   <div class="flex flex-wrap items-center gap-2"><span class="min-w-0 flex-1 truncate font-medium" translate="no">{f.name}</span>
    {#if f.private}<Badge variant="secondary"><EyeOff/>Private</Badge>{/if}
    <Badge variant={f.password ? 'default' : 'outline'}>{f.password ? 'Own password' : 'No password of its own'}</Badge>
    {#if pw.id !== f.id}<Button size="sm" variant="outline" onclick={() => openPw(f.id)}>{f.password ? 'Change password' : 'Set a password'}</Button>{/if}
   </div>
   {#if pw.id === f.id}<form class="grid gap-3 rounded-md bg-muted/40 p-3" onsubmit={e => savePassword(e)}>
    <fieldset class="grid gap-3 sm:grid-cols-3" disabled={pw.busy}>
     <label class="grid gap-1.5"><span class="label">Your account’s password</span><Input type="password" required maxlength={72} autocomplete="current-password" bind:value={pw.account}/></label>
     <label class="grid gap-1.5"><span class="label">New password of {f.name}</span><Input type="password" required minlength={8} maxlength={72} autocomplete="new-password" bind:value={pw.password}/></label>
     <label class="grid gap-1.5"><span class="label">The same again</span><Input type="password" required minlength={8} maxlength={72} autocomplete="new-password" bind:value={pw.confirm}/></label>
    </fieldset>
    {#if pw.error}<p class="text-destructive text-sm" role="alert">{pw.error}</p>{/if}
    <div class="flex flex-wrap gap-2"><Button type="submit" size="sm" disabled={pw.busy}>{pw.busy ? 'Saving…' : 'Save password'}</Button>
     {#if f.password && !f.private}<Button type="button" size="sm" variant="ghost" disabled={pw.busy || !pw.account} title={pw.account ? '' : 'Enter your account’s password first'} onclick={e => savePassword(e as unknown as SubmitEvent, true)}>Remove its password</Button>{/if}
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
  <Card.Description>A private company is left off the company switch of your other companies and has no M-Pin. It opens only by signing in with its own password{main ? ' (for this one, your account’s)' : ''}, on one device at a time: signing in on another device signs the first one out. You can also hold it to one device.</Card.Description>
 </Card.Header>
 <Card.Content>
  {#if loadError}<p class="text-destructive text-sm" role="alert">{loadError} <button type="button" class="underline" onclick={load}>Try again</button></p>
  {:else if !privacy}<p class="label">Loading…</p>
  {:else}<form class="grid gap-4" onsubmit={savePrivacy}>
   <fieldset class="grid gap-4" disabled={form.busy}>
    <label class="flex items-start gap-3 rounded-md border p-3"><input type="checkbox" class="mt-1" bind:checked={form.private} disabled={!main && !privacy.password}/>
     <span class="grid gap-0.5"><span class="font-medium">Private company</span><span class="label">{!main && !privacy.password ? 'Give it a password of its own first, under Company passwords.' : form.private ? 'Off the company switch and M-Pins; one device at a time.' : 'It shows on the company switch and can have M-Pins.'}</span></span></label>
    {#if form.private}<div class="grid gap-2" role="radiogroup" aria-label="Devices it opens on">
     <span class="label">Opens on</span>
     <label class="flex items-center gap-3 rounded-md border px-3 py-2"><input type="radio" name="only-device" value="" bind:group={form.only}/><span>Any device, one at a time</span></label>
     {#each privacy.devices as d (d.ref)}<label class="flex items-center gap-3 rounded-md border px-3 py-2"><input type="radio" name="only-device" value={d.ref} bind:group={form.only}/><Monitor class="size-4 shrink-0 text-muted-foreground"/><span class="min-w-0 flex-1 truncate">Only {d.name}</span>{#if d.current}<Badge variant="secondary">This device</Badge>{/if}<span class="label shrink-0">{dateLabel(d.at)}</span></label>{/each}
     {#if !privacy.devices.some(d => d.current)}<label class="flex items-center gap-3 rounded-md border px-3 py-2"><input type="radio" name="only-device" value="this" bind:group={form.only}/><Monitor class="size-4 shrink-0 text-muted-foreground"/><span>Only this device</span></label>{/if}
     <p class="label">Held to one device, it refuses every other device, even with the right password.</p>
    </div>{/if}
    {#if changed}<label class="grid max-w-xs gap-1.5"><span class="label">Your account’s password</span><Input type="password" required maxlength={72} autocomplete="current-password" bind:value={form.account}/></label>{/if}
   </fieldset>
   {#if form.error}<p class="text-destructive text-sm" role="alert">{form.error}</p>{/if}
   {#if changed}<div><Button type="submit" disabled={form.busy}>{form.busy ? 'Saving…' : 'Save privacy'}</Button></div>{/if}
  </form>{/if}
 </Card.Content>
</Card.Root>
