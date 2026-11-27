<script lang="ts">
 import { untrack } from 'svelte';
 import { Building2, KeyRound, LockKeyhole } from '@lucide/svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import PinPad from './PinPad.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Every switch of company asks first (store.unlocking):
 // - a company this device keeps an M-Pin for: its 6-digit M-Pin, sent the moment the sixth digit is in;
 // - the registered company: that, or the account's password;
 // - a company not on this device yet (just registered, or a new device): the account's password, and once in it, its M-Pin is
 //   added under Settings → Devices (a company adds only itself to a device).
 let { store }: { store: WorkspaceStore } = $props();
 let firm = $derived(store.unlocking);
 let password = $state(''); let pin = $state(''); let busy = $state(false); let error = $state(''); let usePassword = $state(false);
 // Each company asked for starts afresh (by its id: the same company read again keeps its error).
 let firmId = $derived(firm?.id);
 $effect(() => { void firmId; untrack(() => { password = ''; pin = ''; error = ''; usePassword = false; }); });
 let mode = $derived(!firm ? '' : firm.pin && !usePassword ? 'pin' : 'password');
 async function unlock(secret: { password?: string; mpin?: string }) {
  if (!firm) return;
  busy = true; error = '';
  try { await store.switchFirm(firm.id, secret); }
  catch (e) { error = (e as Error).message; pin = ''; }
  finally { busy = false; }
 }
 function submit(e: SubmitEvent) { e.preventDefault(); if (password) void unlock({ password }); }
</script>
<Dialog.Root open={!!firm} onOpenChange={o => { if (!o && !busy) store.unlocking = null; }}>
 <Dialog.Content class="sm:max-w-sm">
  {#if firm}
   <Dialog.Header>
    <div class="mb-1 grid size-10 place-items-center rounded-full bg-black text-white">{#if mode === 'pin'}<LockKeyhole class="size-5"/>{:else}<KeyRound class="size-5"/>{/if}</div>
    <Dialog.Title>Switch to {firm.name}</Dialog.Title>
    <Dialog.Description>
     {#if mode === 'pin'}Enter the M-Pin of {firm.name} on this device. Every switch asks for it.
     {:else if firm.main || firm.pin}{firm.name} opens with your account’s password{firm.pin ? '' : ', or with an M-Pin once you add it to this device under Settings → Devices'}.
     {:else}{firm.name} has no M-Pin on this device yet, so it opens with your account’s password. Once in it, add its M-Pin under Settings → Devices.{/if}
    </Dialog.Description>
   </Dialog.Header>
   <div class="flex items-center gap-2 rounded-md border px-3 py-2 text-sm"><Building2 class="text-muted-foreground size-4 shrink-0"/><span class="min-w-0 flex-1 truncate font-medium">{firm.name}</span><span class="label">{firm.gstin || 'No GSTIN'}</span></div>
   {#if mode === 'pin'}
    <PinPad bind:value={pin} {busy} label={`M-Pin of ${firm.name}`} done={p => void unlock({ mpin: p })}/>
    {#if error}<p class="text-destructive text-center text-sm" role="alert">{error}</p>{:else if busy}<p class="label text-center">Opening…</p>{/if}
    <div class="flex flex-wrap items-center justify-between gap-2 text-sm">
     {#if firm.main}<Button variant="link" size="sm" class="h-auto p-0 text-current underline font-medium" disabled={busy} onclick={() => { usePassword = true; error = ''; }}>Use password instead</Button>{:else}<span class="label">Forgot it? Switch in with your password after removing it under Settings → Devices.</span>{/if}
     <Button variant="link" size="sm" class="h-auto p-0 text-current underline label" disabled={busy} onclick={() => store.unlocking = null}>Cancel</Button>
    </div>
   {:else if mode === 'password'}
    <form class="grid gap-3" onsubmit={submit}>
     <label class="grid gap-1.5"><span class="label">Your account’s password</span><Input type="password" bind:value={password} required maxlength={72} autocomplete="current-password"/></label>
     {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
     <div class="flex flex-wrap justify-end gap-2">{#if firm.pin}<Button type="button" variant="ghost" disabled={busy} onclick={() => { usePassword = false; error = ''; }}>Use M-Pin</Button>{/if}<Button type="button" variant="ghost" disabled={busy} onclick={() => store.unlocking = null}>Cancel</Button><Button type="submit" disabled={busy || !password}>{busy ? 'Opening…' : 'Switch'}</Button></div>
    </form>
   {/if}
  {/if}
 </Dialog.Content>
</Dialog.Root>
