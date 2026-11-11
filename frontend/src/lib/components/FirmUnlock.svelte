<script lang="ts">
 import { untrack } from 'svelte';
 import { Building2, LockKeyhole } from '@lucide/svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import PinPad from './PinPad.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Switching to a company this sign-in has not opened (store.unlocking). Other companies have no password: one locked with its own
 // M-Pin asks for it (the same on every device; five wrong ones lock it for 15 minutes). One without an M-Pin opens with the account's
 // password, asked for only when this sign-in opened nothing but a locked company. Once opened, it stays open until signing out.
 let { store }: { store: WorkspaceStore } = $props();
 let firm = $derived(store.unlocking);
 let password = $state(''); let pin = $state(''); let busy = $state(false); let error = $state(''); let locked = $state(false);
 // Each company asked for starts afresh.
 $effect(() => { void firm?.id; untrack(() => { password = ''; pin = ''; error = ''; locked = false; }); });
 async function unlock(secret: { password?: string; mpin?: string }) {
  if (!firm) return;
  busy = true; error = '';
  try { await store.switchFirm(firm.id, secret); }
  catch (e) { error = (e as Error).message; pin = ''; locked = (e as { status?: number }).status === 429; }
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
    <Dialog.Description>{firm.locked ? `${firm.name} is locked with its own M-Pin. Enter it to switch to the company.` : `${firm.name} opens with your account's password.`} It then stays open until you sign out.</Dialog.Description>
   </Dialog.Header>
   <div class="flex items-center gap-2 rounded-md border px-3 py-2 text-sm"><Building2 class="text-muted-foreground size-4 shrink-0"/><span class="min-w-0 flex-1 truncate font-medium">{firm.name}</span><span class="label">{firm.gstin || 'No GSTIN'}</span></div>
   {#if firm.locked}
    <PinPad length={firm.pin || 4} bind:value={pin} busy={busy || locked} label={`M-Pin of ${firm.name}`} done={p => void unlock({ mpin: p })}/>
    {#if error}<p class="text-destructive text-center text-sm" role="alert">{error}</p>{/if}
    <p class="label text-center">Forgot it? From the company you registered, change it under Settings → Companies with your account's password.</p>
   {:else}
    <form class="grid gap-3" onsubmit={submit}>
     <label class="grid gap-1.5"><span class="label">Your account’s password</span><Input type="password" bind:value={password} required maxlength={72} autocomplete="current-password"/></label>
     {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
     <div class="flex justify-end gap-2"><Button type="button" variant="ghost" disabled={busy} onclick={() => store.unlocking = null}>Cancel</Button><Button type="submit" disabled={busy || !password}>{busy ? 'Opening…' : 'Open company'}</Button></div>
    </form>
   {/if}
  {/if}
 </Dialog.Content>
</Dialog.Root>
