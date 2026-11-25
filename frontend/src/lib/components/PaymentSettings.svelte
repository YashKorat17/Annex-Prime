<script lang="ts">
 import { CircleCheck, Copy, Landmark, Pencil, ShieldCheck, Smartphone, Trash2, Wallet } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Badge } from '$lib/components/ui/badge';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { api, type Reply } from '$lib/api';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Settings → Payments (backend payments.go): where payment links pay into. Directly: the bank account and UPI ID saved under
 // Settings → Business, which a link needs first. Through PhonePe: the business's own merchant credentials from PhonePe's dashboard
 // (Developer Settings: Client ID, Client Secret, Client Version), checked by asking PhonePe for a token before they are kept; the
 // secret is sealed on the server and never shown again. PhonePe then settles into the account the business registered with it.
 let { store, canEdit }: { store: WorkspaceStore; canEdit: boolean } = $props();
 type Setup = { gateway: { clientId: string; clientVersion: string; live: boolean; set: boolean; updatedBy?: string; updatedAt?: string }; bank?: { name?: string; holder?: string; account: string; ifsc: string; branch?: string }; upi?: string; webhook: string };
 let setup = $state<Setup | null>(null); let error = $state(''); let busy = $state(false); let editing = $state(false);
 let form = $state({ clientId: '', clientSecret: '', clientVersion: '1', live: false });
 async function load() { try { setup = (await api<Reply<Setup>>('/payment-gateway')).data; error = ''; const g = setup.gateway; form = { clientId: g.clientId ?? '', clientSecret: '', clientVersion: g.clientVersion || '1', live: g.live }; editing = !g.set; } catch (e) { error = (e as Error).message; } }
 $effect(() => { void store.company.id; void load(); });
 async function save(e?: SubmitEvent) { e?.preventDefault(); busy = true; try { const r = await api<Reply>('/payment-gateway', 'PUT', { ...form, clientId: form.clientId.trim(), clientSecret: form.clientSecret.trim() }); toast.success(r.message); await load(); } catch (err) { toast.error((err as Error).message); } finally { busy = false; } }
 async function remove() { busy = true; try { const r = await api<Reply>('/payment-gateway', 'PUT', { clientId: '' }); toast.success(r.message); await load(); } catch (err) { toast.error((err as Error).message); } finally { busy = false; } }
 async function copy(text: string) { try { await navigator.clipboard.writeText(text); toast.success('Copied'); } catch { toast.error('Copying is blocked in this browser.'); } }
 const card = 'grid min-w-0 gap-4 rounded-lg border bg-white p-4 sm:p-5';
 let direct = $derived(!!setup && (!!setup.upi || !!setup.bank?.account));
</script>

{#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
{#if setup}
 <section class={card}>
  <div class="flex flex-wrap items-start gap-3"><span class="grid size-10 place-items-center rounded-lg bg-muted"><Landmark class="size-5"/></span><div class="grid min-w-0 flex-1 gap-0.5"><h3 class="font-semibold">Direct payments</h3><p class="label">Payment links show these, with a UPI QR code for the amount. A customer who pays this way sends you the reference, and you mark the link paid.</p></div>{#if direct}<Badge variant="outline" class="border-emerald-300 text-emerald-700"><CircleCheck/>Ready</Badge>{:else}<Badge variant="destructive">Needed first</Badge>{/if}</div>
  <dl class="grid gap-3 sm:grid-cols-2">
   <div class="grid gap-0.5 rounded-md bg-muted/60 p-3"><dt class="label flex items-center gap-1.5 text-xs"><Landmark class="size-3.5"/>Bank account</dt><dd class="font-medium">{#if setup.bank?.account}{setup.bank.holder || store.company.name} · {setup.bank.account}<span class="label block text-xs">{setup.bank.ifsc}{setup.bank.name ? ` · ${setup.bank.name}` : ''}</span>{:else}<span class="label">None</span>{/if}</dd></div>
   <div class="grid gap-0.5 rounded-md bg-muted/60 p-3"><dt class="label flex items-center gap-1.5 text-xs"><Smartphone class="size-3.5"/>UPI ID</dt><dd class="font-medium" translate="no">{setup.upi || 'None'}</dd></div>
  </dl>
  {#if canEdit}<Button variant="outline" size="sm" class="justify-self-start" href="/settings?tab=business"><Pencil data-icon="inline-start"/>Change in Business</Button>{/if}
 </section>

 <section class={card}>
  <div class="flex flex-wrap items-start gap-3">
   <span class="grid size-10 place-items-center rounded-lg bg-[#5f259f] text-white"><Wallet class="size-5"/></span>
   <div class="grid min-w-0 flex-1 gap-0.5"><h3 class="font-semibold">PhonePe Payment Gateway</h3><p class="label">Take UPI, cards and net banking on payment links. PhonePe settles into the bank account you registered with it, and each link turns Paid by itself.</p></div>
   {#if setup.gateway.set}<Badge class={setup.gateway.live ? 'bg-emerald-600 text-white' : 'bg-amber-500 text-white'}>{setup.gateway.live ? 'Live' : 'Sandbox'}</Badge>{:else}<Badge variant="outline">Not connected</Badge>{/if}
  </div>
  {#if setup.gateway.set && !editing}
   <dl class="grid gap-2 text-sm sm:grid-cols-3">
    <div><dt class="label text-xs">Client ID</dt><dd class="font-medium break-all" translate="no">{setup.gateway.clientId}</dd></div>
    <div><dt class="label text-xs">Client Version</dt><dd class="font-medium">{setup.gateway.clientVersion}</dd></div>
    <div><dt class="label text-xs">Client Secret</dt><dd class="font-medium">Saved, sealed</dd></div>
   </dl>
   {#if canEdit}<div class="flex flex-wrap gap-2"><Button size="sm" variant="outline" onclick={() => editing = true}><Pencil data-icon="inline-start"/>Change</Button><Button size="sm" variant="ghost" disabled={busy} onclick={remove}><Trash2 data-icon="inline-start"/>Disconnect</Button></div>{/if}
  {:else if canEdit}
   <form class="grid gap-3" onsubmit={save}>
    <ToggleGroup.Root type="single" variant="outline" value={form.live ? 'live' : 'sandbox'} onValueChange={v => { if (v) form.live = v === 'live'; }} class="justify-start" aria-label="PhonePe environment">
     <ToggleGroup.Item value="sandbox" class="px-4">Sandbox (test)</ToggleGroup.Item><ToggleGroup.Item value="live" class="px-4">Live</ToggleGroup.Item>
    </ToggleGroup.Root>
    <div class="grid gap-3 sm:grid-cols-[1fr_8rem]">
     <label class="field"><span class="label">Client ID</span><Input bind:value={form.clientId} required maxlength={100} autocomplete="off" spellcheck={false}/></label>
     <label class="field"><span class="label">Client Version</span><Input bind:value={form.clientVersion} inputmode="numeric" maxlength={6}/></label>
    </div>
    <label class="field"><span class="label">Client Secret</span><Input type="password" bind:value={form.clientSecret} maxlength={200} autocomplete="new-password" placeholder={setup.gateway.set ? 'Saved: leave blank to keep it' : ''}/></label>
    <p class="label text-xs">In the PhonePe Business dashboard: Developer Settings → API keys. Use the sandbox keys to test first, then the live ones.</p>
    <div class="flex flex-wrap gap-2"><Button type="submit" disabled={busy || !form.clientId.trim()}><ShieldCheck data-icon="inline-start"/>{busy ? 'Checking with PhonePe…' : 'Save and test'}</Button>{#if setup.gateway.set}<Button type="button" variant="ghost" onclick={() => { editing = false; }}>Cancel</Button>{/if}</div>
   </form>
  {:else}<p class="label">Only the owner or an administrator connects PhonePe.</p>{/if}
  {#if setup.gateway.set}
   <div class="grid gap-1.5 rounded-md border border-dashed p-3 text-sm">
    <span class="font-medium">Webhook (recommended)</span>
    <span class="label text-xs">In PhonePe’s dashboard → Webhooks, add this address for payment link events, with any username and password, so links turn Paid the moment they are paid.</span>
    <div class="flex items-center gap-2"><code class="min-w-0 flex-1 truncate rounded bg-muted px-2 py-1 text-xs">{setup.webhook}</code><Button size="sm" variant="ghost" onclick={() => copy(setup!.webhook)}><Copy data-icon="inline-start"/>Copy</Button></div>
   </div>
  {/if}
 </section>
{/if}
