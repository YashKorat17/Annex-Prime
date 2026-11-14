<script lang="ts">
 import { untrack } from 'svelte';
 import { Building2, KeyRound, LockKeyhole } from '@lucide/svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import PinPad from './PinPad.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Switching to a company that waits on something (store.unlocking). Other companies have no password, only an M-Pin of their own,
 // the same on every device:
 // - a firm locked with its M-Pin that this sign-in has not opened asks for it (five wrong ones lock it for 15 minutes);
 // - a firm with no M-Pin yet, or one whose M-Pin was forgotten, is given a new one with the account's password, and nothing else;
 // - the registered company, on a sign-in that opened only a firm, takes this device's M-Pin or the account's password.
 // Once opened, a company stays open until signing out.
 let { store }: { store: WorkspaceStore } = $props();
 let firm = $derived(store.unlocking);
 let password = $state(''); let pin = $state(''); let busy = $state(false); let error = $state(''); let locked = $state(false);
 let next = $state({ pin: '', again: '' });
 // reset: setting a new M-Pin for a locked firm whose M-Pin is forgotten; usePassword: the registered company by the password.
 let reset = $state(false); let usePassword = $state(false);
 // Each company asked for starts afresh.
 $effect(() => { void firm?.id; untrack(() => { password = ''; pin = ''; error = ''; locked = false; next = { pin: '', again: '' }; reset = false; usePassword = false; }); });
 let mode = $derived(!firm ? '' : firm.main ? (usePassword || !firm.pin ? 'password' : 'device') : firm.locked && !reset ? 'pin' : 'set');
 const pinRule = /^[0-9]{4,6}$/;
 async function unlock(secret: { password?: string; mpin?: string }) {
  if (!firm) return;
  busy = true; error = '';
  try { await store.switchFirm(firm.id, secret); }
  catch (e) { error = (e as Error).message; pin = ''; locked = (e as { status?: number }).status === 429; }
  finally { busy = false; }
 }
 function submit(e: SubmitEvent) { e.preventDefault(); if (password) void unlock({ password }); }
 // A new M-Pin, set with the account's password only; this sign-in then has the firm open, so the switch goes straight on.
 async function setPin(e: SubmitEvent) {
  e.preventDefault(); if (!firm) return;
  if (!pinRule.test(next.pin)) { error = 'The M-Pin is 4 to 6 digits.'; return; }
  if (next.pin !== next.again) { error = 'The two M-Pins do not match.'; return; }
  busy = true; error = '';
  const id = firm.id;
  try { await store.setFirmPin(id, next.pin, password); await store.switchFirm(id, { mpin: next.pin }); }
  catch (err) { error = (err as Error).message; }
  finally { busy = false; }
 }
</script>
<Dialog.Root open={!!firm} onOpenChange={o => { if (!o && !busy) store.unlocking = null; }}>
 <Dialog.Content class="sm:max-w-sm">
  {#if firm}
   <Dialog.Header>
    <div class="mb-1 grid size-10 place-items-center rounded-full bg-black text-white">{#if mode === 'set'}<KeyRound class="size-5"/>{:else}<LockKeyhole class="size-5"/>{/if}</div>
    <Dialog.Title>{mode === 'set' ? (firm.locked ? `New M-Pin for ${firm.name}` : `Set the M-Pin of ${firm.name}`) : `Open ${firm.name}`}</Dialog.Title>
    <Dialog.Description>
     {#if mode === 'pin'}{firm.name} is locked with its own M-Pin, the same on every device. Enter it to switch to the company. It then stays open until you sign out.
     {:else if mode === 'set'}{firm.locked ? `Forgot it? Give ${firm.name} a new M-Pin with your account’s password; your other devices then need the new one.` : `${firm.name} has no password, only an M-Pin of its own. Give it one with your account’s password; it then opens with that M-Pin on every device.`}
     {:else if mode === 'device'}{firm.name} opens with this device’s M-Pin or your account’s password. It then stays open until you sign out.
     {:else}{firm.name} opens with your account’s password. It then stays open until you sign out.{/if}
    </Dialog.Description>
   </Dialog.Header>
   <div class="flex items-center gap-2 rounded-md border px-3 py-2 text-sm"><Building2 class="text-muted-foreground size-4 shrink-0"/><span class="min-w-0 flex-1 truncate font-medium">{firm.name}</span><span class="label">{firm.gstin || 'No GSTIN'}</span></div>
   {#if mode === 'pin' || mode === 'device'}
    {#key mode}<PinPad length={firm.pin || undefined} bind:value={pin} busy={busy || locked} label={mode === 'pin' ? `M-Pin of ${firm.name}` : 'M-Pin of this device'} done={p => void unlock({ mpin: p })}/>{/key}
    {#if error}<p class="text-destructive text-center text-sm" role="alert">{error}</p>{:else if busy}<p class="label text-center">Opening…</p>{/if}
    {#if !firm.pin}<Button disabled={busy || pin.length < 4} onclick={() => void unlock({ mpin: pin })}>Open company</Button>{/if}
    <div class="flex flex-wrap items-center justify-between gap-2 text-sm">
     {#if mode === 'pin'}<button type="button" class="font-medium underline underline-offset-2" disabled={busy} onclick={() => { reset = true; error = ''; }}>Forgot the M-Pin?</button>
     {:else}<button type="button" class="font-medium underline underline-offset-2" disabled={busy} onclick={() => { usePassword = true; error = ''; }}>Use password instead</button>{/if}
     <button type="button" class="label underline underline-offset-2" disabled={busy} onclick={() => store.unlocking = null}>Cancel</button>
    </div>
   {:else if mode === 'set'}
    <form class="grid gap-3" onsubmit={setPin}>
     <label class="grid gap-1.5"><span class="label">Your account’s password</span><Input type="password" bind:value={password} required maxlength={72} autocomplete="current-password"/></label>
     <div class="grid grid-cols-2 gap-3">
      <label class="grid gap-1.5"><span class="label">New M-Pin (4–6 digits)</span><Input type="password" bind:value={next.pin} required inputmode="numeric" pattern={'[0-9]{4,6}'} minlength={4} maxlength={6} autocomplete="off" class="text-center tracking-[0.4em]"/></label>
      <label class="grid gap-1.5"><span class="label">Confirm it</span><Input type="password" bind:value={next.again} required inputmode="numeric" pattern={'[0-9]{4,6}'} minlength={4} maxlength={6} autocomplete="off" class="text-center tracking-[0.4em]"/></label>
     </div>
     <p class="label">Not a run like 1111 or 1234.</p>
     {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
     <div class="flex justify-end gap-2"><Button type="button" variant="ghost" disabled={busy} onclick={() => { if (firm?.locked) { reset = false; error = ''; } else store.unlocking = null; }}>{firm.locked ? 'Back' : 'Cancel'}</Button><Button type="submit" disabled={busy}>{busy ? 'Saving…' : 'Save and open'}</Button></div>
    </form>
   {:else}
    <form class="grid gap-3" onsubmit={submit}>
     <label class="grid gap-1.5"><span class="label">Your account’s password</span><Input type="password" bind:value={password} required maxlength={72} autocomplete="current-password"/></label>
     {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
     <div class="flex justify-end gap-2">{#if firm.pin}<Button type="button" variant="ghost" disabled={busy} onclick={() => { usePassword = false; error = ''; }}>Use M-Pin</Button>{/if}<Button type="button" variant="ghost" disabled={busy} onclick={() => store.unlocking = null}>Cancel</Button><Button type="submit" disabled={busy || !password}>{busy ? 'Opening…' : 'Open company'}</Button></div>
    </form>
   {/if}
  {/if}
 </Dialog.Content>
</Dialog.Root>
