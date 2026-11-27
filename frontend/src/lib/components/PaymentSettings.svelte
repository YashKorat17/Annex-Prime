<script lang="ts">
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import SettingsCard from './SettingsCard.svelte';
 import { CircleCheck, Landmark, Pencil, RefreshCw, Smartphone, Wallet } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Badge } from '$lib/components/ui/badge';
 import { api, type Reply } from '$lib/api';
 import { money, percent, whenLabel } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Settings → Payments (backend splits.go, payments.go). AnnexOne has one PhonePe account, so no business keeps a Client ID: online
 // payments on retail links and payment links go through AnnexOne's, which keeps each payment's split (AnnexOne's fee and this
 // business's share) and pays the shares out to the bank account or UPI ID saved under Settings → Business. Those details are also
 // what payment links show for paying directly. This page shows what is due, each payment and each payout.
 let { store, canEdit }: { store: WorkspaceStore; canEdit: boolean } = $props();
 type Bank = { name?: string; holder?: string; account: string; ifsc: string; branch?: string };
 type Split = { id: string; source: string; code: string; name?: string; amountPaise: number; feeBps: number; feePaise: number; netPaise: number; ref?: string; mode?: string; state: string; paidAt: string; settledAt?: string };
 type Payout = { id: string; amountPaise: number; count: number; method: string; to?: string; ref: string; at: string };
 type Setup = { online: boolean; sandbox: boolean; feeBps: number; bank?: Bank; upi?: string; payout: { method: string; to: string }; duePaise: number; dueCount: number; splits: Split[]; settlements: Payout[] };
 let setup = $state<Setup | null>(null); let error = $state(''); let busy = $state(false);
 async function load() { busy = true; try { setup = (await api<Reply<Setup>>('/payouts')).data; error = ''; } catch (e) { error = (e as Error).message; } finally { busy = false; } }
 $effect(() => { void store.company.id; void load(); });
 let direct = $derived(!!setup && (!!setup.upi || !!setup.bank?.account));
 const sources: Record<string, string> = { web: 'Shop order', paylink: 'Payment link', refund: 'Refund' };
 const states: Record<string, string> = { due: 'Due to you', settled: 'Paid out', refunded: 'Refunded' };
</script>

{#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
{#if setup}
 <SettingsCard>
  <div class="flex flex-wrap items-start gap-3"><span class="grid size-10 place-items-center rounded-lg bg-muted"><Landmark class="size-5"/></span><div class="grid min-w-0 flex-1 gap-0.5"><h3 class="font-semibold">Your bank account and UPI ID</h3><p class="label">Payment links show these for paying you directly, and AnnexOne pays your share of online payments into them.</p></div>{#if direct}<Badge variant="outline" class="border-emerald-300 text-emerald-700"><CircleCheck/>Ready</Badge>{:else}<Badge variant="destructive">Needed first</Badge>{/if}</div>
  <dl class="grid gap-3 sm:grid-cols-2">
   <div class="grid gap-0.5 rounded-md bg-muted/60 p-3"><dt class="label flex items-center gap-1.5 text-xs"><Landmark class="size-3.5"/>Bank account</dt><dd class="font-medium">{#if setup.bank?.account}{setup.bank.holder || store.company.name} · {setup.bank.account}<span class="label block text-xs">{setup.bank.ifsc}{setup.bank.name ? ` · ${setup.bank.name}` : ''}</span>{:else}<span class="label">None</span>{/if}</dd></div>
   <div class="grid gap-0.5 rounded-md bg-muted/60 p-3"><dt class="label flex items-center gap-1.5 text-xs"><Smartphone class="size-3.5"/>UPI ID</dt><dd class="font-medium" translate="no">{setup.upi || 'None'}</dd></div>
  </dl>
  {#if canEdit}<Button variant="outline" size="sm" class="justify-self-start" href="/settings?tab=business"><Pencil data-icon="inline-start"/>Change in Business</Button>{/if}
 </SettingsCard>

 <SettingsCard>
  <div class="flex flex-wrap items-start gap-3">
   <span class="grid size-10 place-items-center rounded-lg bg-[#5f259f] text-white"><Wallet class="size-5"/></span>
   <div class="grid min-w-0 flex-1 gap-0.5"><h3 class="font-semibold">Online payments through AnnexOne</h3><p class="label">Retail shopping links and payment links take UPI, cards and net banking on PhonePe, on AnnexOne's account. Each payment is split: AnnexOne's fee{setup.feeBps ? ` (${percent(setup.feeBps)})` : ''} and your share, which AnnexOne pays out to {setup.payout.to || 'your bank account'}.</p></div>
   {#if setup.online && direct}<Badge class={setup.sandbox ? 'bg-amber-500 text-white' : 'bg-emerald-600 text-white'}>{setup.sandbox ? 'Test mode' : 'On'}</Badge>{:else if setup.online}<Badge variant="destructive">Add your account</Badge>{:else}<Badge variant="outline">Off for now</Badge>{/if}
  </div>
  <div class="grid gap-3 sm:grid-cols-3">
   <div class="grid gap-0.5 rounded-md border px-4 py-3"><span class="label text-xs">Due to you</span><span use:fit class="text-xl font-semibold tabular-nums">{money(setup.duePaise)}</span><span class="label text-xs">{setup.dueCount} payment{setup.dueCount === 1 ? '' : 's'}</span></div>
   <div class="grid gap-0.5 rounded-md border px-4 py-3"><span class="label text-xs">Paid out</span><span use:fit class="text-xl font-semibold tabular-nums">{money(setup.settlements.reduce((s, x) => s + x.amountPaise, 0))}</span><span class="label text-xs">{setup.settlements.length} transfer{setup.settlements.length === 1 ? '' : 's'}</span></div>
   <div class="grid gap-0.5 rounded-md border px-4 py-3"><span class="label text-xs">AnnexOne's fee</span><span use:fit class="text-xl font-semibold tabular-nums">{percent(setup.feeBps)}</span><span class="label text-xs">of each payment</span></div>
  </div>
  <div class="flex items-center justify-between gap-2"><span class="font-medium">Payments</span><Button size="sm" variant="ghost" disabled={busy} onclick={load}><RefreshCw data-icon="inline-start"/>Reload</Button></div>
  {#if setup.splits.length}<div class="overflow-x-auto rounded-md border"><Table.Root class="w-full min-w-[40rem] text-sm"><thead class="bg-muted text-left"><tr><th class="px-3 py-2 font-medium">Payment</th><th class="px-3 py-2 font-medium">Date</th><th class="px-3 py-2 text-right font-medium">Amount</th><th class="px-3 py-2 text-right font-medium">Fee</th><th class="px-3 py-2 text-right font-medium">Your share</th><th class="px-3 py-2 font-medium">Status</th></tr></thead><tbody>
   {#each setup.splits as x (x.id)}<tr class="border-t">
    <td class="px-3 py-2"><div class="font-medium">{x.code}</div><div class="label text-xs">{sources[x.source] ?? x.source}{x.name ? ` · ${x.name}` : ''}{x.mode ? ` · ${x.mode.replace(/_/g, ' ').toLowerCase()}` : ''}</div></td>
    <td class="px-3 py-2 whitespace-nowrap">{whenLabel(x.paidAt)}</td>
    <td class="px-3 py-2 text-right tabular-nums">{money(x.amountPaise)}</td>
    <td class="px-3 py-2 text-right tabular-nums">{money(x.feePaise)}</td>
    <td class="px-3 py-2 text-right font-medium tabular-nums">{money(x.netPaise)}</td>
    <td class="px-3 py-2"><span class={['rounded-full px-2 py-0.5 text-xs font-medium', x.state === 'settled' ? 'bg-emerald-100 text-emerald-800' : x.state === 'due' ? 'bg-sky-100 text-sky-800' : 'bg-muted']}>{states[x.state] ?? x.state}</span>{#if x.settledAt}<div class="label text-xs">{whenLabel(x.settledAt)}</div>{/if}</td>
   </tr>{/each}
  </tbody></Table.Root></div>{:else}<p class="label py-2">No online payments yet. They show here as buyers pay on your retail links and payment links.</p>{/if}
  {#if setup.settlements.length}<div class="grid gap-2"><span class="font-medium">Payouts from AnnexOne</span><ul class="grid gap-1.5">{#each setup.settlements as p (p.id)}<li class="flex flex-wrap items-center justify-between gap-2 rounded-md border px-3 py-2 text-sm"><span><span class="font-medium tabular-nums">{money(p.amountPaise)}</span> <span class="label">for {p.count} payment{p.count === 1 ? '' : 's'} · {p.method === 'upi' ? 'UPI' : 'bank transfer'} · {p.ref}</span></span><span class="label text-xs">{whenLabel(p.at)}</span></li>{/each}</ul></div>{/if}
 </SettingsCard>
{/if}
