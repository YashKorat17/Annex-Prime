<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { onMount } from 'svelte';
 import { Banknote, Copy, RefreshCw } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import { api, type Reply } from '$lib/api';
 import { money, percent, whenLabel } from '$lib/types';
 // Master console → Plans → Payments → Settlements (backend payments.rs): the online payments AnnexOne's PhonePe took for businesses,
 // split into AnnexOne's fee and each business's share. A business with shares due is listed with where they go (its bank account
 // or UPI ID from Settings → Business); root pays it, then records the transfer's reference here, which marks those shares paid out
 // and tells the business. Refunds of shares already paid out come off the next payout.
 let { locked }: { locked: (e: unknown) => boolean } = $props();
 type Due = { tid: string; company: string; phone?: string; netPaise: number; amountPaise: number; feePaise: number; count: number; since: string; method: string; to: string; upi?: string; bank?: { holder?: string; account: string; ifsc: string; name?: string } };
 type Split = { id: string; company?: string; source: string; code: string; name?: string; amountPaise: number; feePaise: number; netPaise: number; mode?: string; state: string; paidAt: string };
 type Payout = { id: string; company?: string; amountPaise: number; count: number; method: string; to?: string; ref: string; by?: string; at: string };
 type Data = { due: Due[]; splits: Split[]; settlements: Payout[]; feeBps: number };
 let data = $state<Data | null>(null); let busy = $state(false); let paying = $state<Due | null>(null); let ref = $state('');
 async function load() { try { data = (await api<Reply<Data>>('/root/settlements')).data; } catch (e) { if (!locked(e)) toast.error((e as Error).message); } }
 onMount(load);
 async function settle(e: SubmitEvent) {
  e.preventDefault(); const d = paying; if (!d) return; busy = true;
  try { const r = await api<Reply>(`/root/settlements/${encodeURIComponent(d.tid)}`, 'POST', { ref: ref.trim(), amountPaise: d.netPaise }); toast.success(r.message); paying = null; ref = ''; await load(); }
  catch (err) { if (!locked(err)) toast.error((err as Error).message); } finally { busy = false; }
 }
 async function copy(text: string) { try { await navigator.clipboard.writeText(text); toast.success('Copied'); } catch { toast.error('Copying is blocked in this browser.'); } }
 let owed = $derived(data?.due.reduce((s, d) => s + Math.max(d.netPaise, 0), 0) ?? 0);
 let fees = $derived(data?.splits.reduce((s, x) => s + x.feePaise, 0) ?? 0);
</script>

<section class="grid gap-4 rounded-lg border p-4">
 <div class="flex flex-wrap items-start gap-3">
  <span class="grid size-10 place-items-center rounded-lg bg-muted"><Banknote class="size-5"/></span>
  <div class="grid min-w-0 flex-1 gap-0.5"><span class="font-medium">Settlements</span><span class="label">Businesses' shares of the online payments AnnexOne's PhonePe took for them. Pay each to its account, then record the transfer.</span></div>
  {#if owed}<Badge class="bg-amber-500 text-white">{money(owed)} to pay out</Badge>{/if}
  <Button size="sm" variant="ghost" onclick={load}><RefreshCw data-icon="inline-start"/>Reload</Button>
 </div>
 {#if !data}<p class="label">Loading…</p>
 {:else}
  {#if data.due.length}<div class="overflow-x-auto rounded-md border"><Table.Root class="w-full min-w-[46rem] text-sm"><thead class="bg-muted text-left"><tr><th class="px-3 py-2 font-medium">Business</th><th class="px-3 py-2 font-medium">Pay to</th><th class="px-3 py-2 text-right font-medium">Payments</th><th class="px-3 py-2 text-right font-medium">Fee kept</th><th class="px-3 py-2 text-right font-medium">Share due</th><th class="px-3 py-2"></th></tr></thead><tbody>
   {#each data.due as d (d.tid)}<tr class="border-t">
    <td class="px-3 py-2"><div class="font-medium">{d.company || '—'}</div><div class="label text-xs">{d.count} since {whenLabel(d.since)}{d.phone ? ` · ${d.phone}` : ''}</div></td>
    <td class="px-3 py-2">{#if d.to}<span class="flex items-center gap-1"><span class="break-all">{d.to}</span><Button variant="ghost" size="icon-xs" aria-label="Copy account" onclick={() => copy(d.method === 'upi' ? d.upi ?? d.to : d.bank?.account ?? d.to)}><Copy class="size-3.5"/></Button></span>{:else}<span class="text-destructive">No account given</span>{/if}</td>
    <td class="px-3 py-2 text-right tabular-nums">{money(d.amountPaise)}</td>
    <td class="px-3 py-2 text-right tabular-nums">{money(d.feePaise)}</td>
    <td class="px-3 py-2 text-right font-semibold tabular-nums">{money(d.netPaise)}</td>
    <td class="px-3 py-2 text-right">{#if d.netPaise > 0}<Button size="sm" onclick={() => { paying = d; ref = ''; }}>Mark paid</Button>{:else}<span class="label text-xs">Refunds owed</span>{/if}</td>
   </tr>{/each}
  </tbody></Table.Root></div>{:else}<p class="label py-2 text-center">Nothing to pay out.</p>{/if}
  <p class="label text-xs">Fee {percent(data.feeBps)} on new payments · {money(fees)} in fees on the latest {data.splits.length} payments.</p>
  {#if data.settlements.length}<div class="grid gap-2"><span class="font-medium">Paid out</span><ul class="grid gap-1.5">{#each data.settlements as p (p.id)}<li class="flex flex-wrap items-center justify-between gap-2 rounded-md border px-3 py-2 text-sm"><span><span class="font-medium">{p.company}</span> <span class="tabular-nums">{money(p.amountPaise)}</span> <span class="label">· {p.count} payments · {p.method === 'upi' ? 'UPI' : 'bank'} · {p.ref}{p.by ? ` · ${p.by}` : ''}</span></span><span class="label text-xs">{whenLabel(p.at)}</span></li>{/each}</ul></div>{/if}
 {/if}
</section>

<Dialog.Root open={!!paying} onOpenChange={o => { if (!o) paying = null; }}><Dialog.Content class="sm:max-w-md">{#if paying}{@const d = paying}
 <Dialog.Header><Dialog.Title>Paid {money(d.netPaise)} to {d.company}?</Dialog.Title><Dialog.Description>Send it to {d.to || 'their account'} first, then enter the transfer's reference. Their {d.count} shares turn paid out, and they get a notice.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={settle}>
  <label class="field"><span class="label">UTR or UPI reference</span><Input bind:value={ref} required minlength={6} maxlength={40} autocomplete="off"/></label>
  <Button type="submit" disabled={busy || ref.trim().length < 6}>{busy ? 'Saving…' : 'Mark paid out'}</Button>
 </form>
{/if}</Dialog.Content></Dialog.Root>
