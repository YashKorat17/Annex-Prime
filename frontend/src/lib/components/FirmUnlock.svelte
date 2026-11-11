<script lang="ts">
 import { untrack } from 'svelte';
 import { Building2, KeyRound, LockKeyhole } from '@lucide/svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import PinPad from './PinPad.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Switching to a company with a password of its own that this sign-in has not opened (store.unlocking): it takes that
 // company's password, or its M-Pin when this device keeps one. Once given, the company stays open until signing out.
 let { store }: { store: WorkspaceStore } = $props();
 let firm = $derived(store.unlocking);
 let usePassword = $state(false); let password = $state(''); let pin = $state(''); let busy = $state(false); let error = $state('');
 let pinMode = $derived(!!firm?.pin && !usePassword);
 // Each company asked for starts afresh, on its M-Pin when it has one.
 $effect(() => { void firm?.id; untrack(() => { usePassword = false; password = ''; pin = ''; error = ''; }); });
 async function unlock(secret: { password?: string; mpin?: string }) {
  if (!firm) return;
  busy = true; error = '';
  try { await store.switchFirm(firm.id, secret); }
  catch (e) { error = (e as Error).message; pin = ''; const status = (e as { status?: number }).status; if (status === 404 || status === 410) { usePassword = true; } }
  finally { busy = false; }
 }
 function submit(e: SubmitEvent) { e.preventDefault(); if (password) void unlock({ password }); }
</script>
<Dialog.Root open={!!firm} onOpenChange={o => { if (!o && !busy) store.unlocking = null; }}>
 <Dialog.Content class="sm:max-w-sm">
  {#if firm}
   <Dialog.Header>
    <div class="mb-1 grid size-10 place-items-center rounded-full bg-black text-white"><LockKeyhole class="size-5"/></div>
    <Dialog.Title>Open {firm.name}</Dialog.Title>
    <Dialog.Description>{pinMode ? `Enter the M-Pin of ${firm.name} on this device.` : firm.ownPassword ? `${firm.name} has a password of its own. Enter it to switch to the company.` : `${firm.name} opens with your account's password.`} It then stays open until you sign out.</Dialog.Description>
   </Dialog.Header>
   <div class="flex items-center gap-2 rounded-md border px-3 py-2 text-sm"><Building2 class="text-muted-foreground size-4 shrink-0"/><span class="min-w-0 flex-1 truncate font-medium">{firm.name}</span><span class="label">{firm.gstin || 'No GSTIN'}</span></div>
   {#if pinMode}
    <PinPad length={firm.pin} bind:value={pin} {busy} label={`M-Pin of ${firm.name}`} done={p => void unlock({ mpin: p })}/>
    {#if error}<p class="text-destructive text-center text-sm" role="alert">{error}</p>{/if}
    <button type="button" class="justify-self-center text-sm font-medium underline underline-offset-2" disabled={busy} onclick={() => { usePassword = true; error = ''; }}>Use the password instead</button>
   {:else}
    <form class="grid gap-3" onsubmit={submit}>
     <label class="grid gap-1.5"><span class="label">{firm.ownPassword ? `Password of ${firm.name}` : 'Your account’s password'}</span><Input type="password" bind:value={password} required maxlength={72} autocomplete="current-password"/></label>
     {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
     <div class="flex flex-wrap items-center justify-between gap-2">
      {#if firm.pin}<button type="button" class="text-sm font-medium underline underline-offset-2" disabled={busy} onclick={() => { usePassword = false; error = ''; }}><KeyRound class="mr-1 inline size-3.5"/>Use the M-Pin</button>{:else}<span></span>{/if}
      <div class="flex gap-2"><Button type="button" variant="ghost" disabled={busy} onclick={() => store.unlocking = null}>Cancel</Button><Button type="submit" disabled={busy || !password}>{busy ? 'Opening…' : 'Open company'}</Button></div>
     </div>
    </form>
   {/if}
  {/if}
 </Dialog.Content>
</Dialog.Root>
