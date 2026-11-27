<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { onMount } from 'svelte';
 import { CircleCheck, CircleX, Copy, Landmark, Pencil, RefreshCw, ShieldCheck, Wallet } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { api, type Reply } from '$lib/api';
 import { money, percent, whenLabel } from '$lib/types';
 import RootSettlements from './RootSettlements.svelte';
 // Master console → Plans → Payments (backend payments.go, splits.go): AnnexOne's one PhonePe gateway, which takes plan payments on
 // the Plans page and every business's online payments (retail links, payment links: no business has a Client ID of its own), with
 // AnnexOne's fee on those; the bank account and UPI ID owners may pay plans to directly; every plan payment (a bank transfer waits
 // here to be approved or turned down); and the businesses' shares to pay out (RootSettlements).
 let { locked }: { locked: (e: unknown) => boolean } = $props();
 type Order = { id: string; company?: string; ownerName?: string; planName: string; amountPaise: number; method: string; state: string; ref?: string; reason?: string; endsAt?: string; paid?: { at: string; ref?: string; mode?: string; by?: string }; createdAt: string };
 type Data = { gateway: { clientId: string; clientVersion: string; live: boolean; set: boolean; feeBps?: number; bank?: { name?: string; holder?: string; account: string; ifsc: string; branch?: string }; upi?: string }; orders: Order[]; webhook: string };
 let data = $state<Data | null>(null); let busy = $state(false); let editing = $state(false);
 let form = $state({ clientId: '', clientSecret: '', clientVersion: '1', live: false, fee: 0, bank: { name: '', holder: '', account: '', ifsc: '', branch: '' }, upi: '' });
 async function load() {
  try { data = (await api<Reply<Data>>('/root/payments')).data; const g = data.gateway; form = { clientId: g.clientId ?? '', clientSecret: '', clientVersion: g.clientVersion || '1', live: g.live, fee: (g.feeBps ?? 0) / 100, bank: { name: g.bank?.name ?? '', holder: g.bank?.holder ?? '', account: g.bank?.account ?? '', ifsc: g.bank?.ifsc ?? '', branch: g.bank?.branch ?? '' }, upi: g.upi ?? '' }; editing = !g.set && !g.bank?.account && !g.upi; }
  catch (e) { if (!locked(e)) toast.error((e as Error).message); }
 }
 onMount(load);
 async function save(e: SubmitEvent) { e.preventDefault(); busy = true; try { const r = await api<Reply>('/root/payments', 'PUT', { ...form, clientId: form.clientId.trim(), clientSecret: form.clientSecret.trim(), upi: form.upi.trim(), feeBps: Math.round((form.fee || 0) * 100) }); toast.success(r.message); await load(); editing = false; } catch (err) { if (!locked(err)) toast.error((err as Error).message); } finally { busy = false; } }
 async function decide(o: Order, body: Record<string, unknown>) { busy = true; try { const r = await api<Reply>(`/root/plan-orders/${o.id}`, 'POST', body); toast.success(r.message); await load(); } catch (e) { if (!locked(e)) toast.error((e as Error).message); } finally { busy = false; } }
 async function copy(text: string) { try { await navigator.clipboard.writeText(text); toast.success('Copied'); } catch { toast.error('Copying is blocked in this browser.'); } }
 const tone: Record<string, string> = { paid: 'bg-emerald-100 text-emerald-800', pending: 'bg-sky-100 text-sky-800', claimed: 'bg-amber-100 text-amber-900', failed: 'bg-red-100 text-red-800', rejected: 'bg-red-100 text-red-800' };
 const words: Record<string, string> = { paid: 'Paid', pending: 'On PhonePe', claimed: 'Check transfer', failed: 'Failed', rejected: 'Turned down' };
 let waiting = $derived(data?.orders.filter(o => o.state === 'claimed').length ?? 0);
 let received = $derived(data?.orders.filter(o => o.state === 'paid').reduce((s, o) => s + o.amountPaise, 0) ?? 0);
</script>

<section class="grid gap-4 rounded-lg border p-4">
 <div class="flex flex-wrap items-start gap-3">
  <span class="grid size-10 place-items-center rounded-lg bg-[#5f259f] text-white"><Wallet class="size-5"/></span>
  <div class="grid min-w-0 flex-1 gap-0.5"><span class="font-medium">Plan payments</span><span class="label">One PhonePe account for all of AnnexOne: owners buy plans with it (or by bank transfer to the account below, which you approve here), and every business's retail links and payment links take payments through it, split by AnnexOne's fee.</span></div>
  {#if data?.gateway.set}<Badge class={data.gateway.live ? 'bg-emerald-600 text-white' : 'bg-amber-500 text-white'}>PhonePe {data.gateway.live ? 'live' : 'sandbox'}</Badge>{:else}<Badge variant="outline">PhonePe not connected</Badge>{/if}
 </div>
 {#if data}
  {#if !editing}
   <dl class="grid gap-2 text-sm sm:grid-cols-3">
    <div class="rounded-md bg-muted/60 p-3"><dt class="label text-xs">PhonePe Client ID</dt><dd class="font-medium break-all">{data.gateway.clientId || '—'}{#if data.gateway.set}<span class="label block text-xs">Version {data.gateway.clientVersion} · secret sealed</span>{/if}</dd></div>
    <div class="rounded-md bg-muted/60 p-3"><dt class="label flex items-center gap-1 text-xs"><Landmark class="size-3"/>Bank account</dt><dd class="font-medium">{data.gateway.bank?.account ? `${data.gateway.bank.holder || ''} · ${data.gateway.bank.account}` : '—'}{#if data.gateway.bank?.ifsc}<span class="label block text-xs">{data.gateway.bank.ifsc}{data.gateway.bank.name ? ` · ${data.gateway.bank.name}` : ''}</span>{/if}</dd></div>
    <div class="rounded-md bg-muted/60 p-3"><dt class="label text-xs">UPI ID</dt><dd class="font-medium">{data.gateway.upi || '—'}</dd></div>
    <div class="rounded-md bg-muted/60 p-3"><dt class="label text-xs">AnnexOne's fee on businesses' payments</dt><dd class="font-medium">{percent(data.gateway.feeBps ?? 0)}</dd></div>
   </dl>
   <div class="flex flex-wrap items-center gap-2"><Button size="sm" variant="outline" onclick={() => editing = true}><Pencil data-icon="inline-start"/>Change</Button>{#if data.gateway.set}<span class="label flex min-w-0 items-center gap-1 text-xs">Webhook: <code class="truncate">{data.webhook}</code><Button variant="ghost" size="icon-xs" aria-label="Copy webhook" onclick={() => copy(data!.webhook)}><Copy class="size-3.5"/></Button></span>{/if}</div>
  {:else}
   <form class="grid gap-3" onsubmit={save}>
    <ToggleGroup.Root type="single" variant="outline" value={form.live ? 'live' : 'sandbox'} onValueChange={v => { if (v) form.live = v === 'live'; }} class="justify-start" aria-label="PhonePe environment"><ToggleGroup.Item value="sandbox" class="px-4">Sandbox (test)</ToggleGroup.Item><ToggleGroup.Item value="live" class="px-4">Live</ToggleGroup.Item></ToggleGroup.Root>
    <div class="grid gap-3 sm:grid-cols-[1fr_7rem]"><label class="field"><span class="label">PhonePe Client ID (blank: no PhonePe)</span><Input bind:value={form.clientId} maxlength={100} autocomplete="off"/></label><label class="field"><span class="label">Client Version</span><Input bind:value={form.clientVersion} maxlength={6}/></label></div>
    <label class="field"><span class="label">Client Secret</span><Input type="password" bind:value={form.clientSecret} maxlength={200} autocomplete="new-password" placeholder={data.gateway.set ? 'Saved: leave blank to keep it' : ''}/></label>
    <label class="field sm:max-w-xs"><span class="label">AnnexOne's fee on each business payment (%)</span><Input type="number" min="0" max="10" step="0.01" inputmode="decimal" bind:value={form.fee}/><span class="label text-xs">Taken from each retail-link and payment-link payment; the rest is the business's share. 0–10%.</span></label>
    <p class="label mt-1 font-medium">Direct payments to AnnexOne</p>
    <div class="grid gap-3 sm:grid-cols-2">
     <label class="field"><span class="label">Account name</span><Input bind:value={form.bank.holder} maxlength={100}/></label>
     <label class="field"><span class="label">Bank</span><Input bind:value={form.bank.name} maxlength={80}/></label>
     <label class="field"><span class="label">Account number</span><Input bind:value={form.bank.account} inputmode="numeric" maxlength={24}/></label>
     <label class="field"><span class="label">IFSC</span><Input bind:value={form.bank.ifsc} maxlength={11} oninput={e => form.bank.ifsc = e.currentTarget.value.toUpperCase()}/></label>
     <label class="field"><span class="label">Branch</span><Input bind:value={form.bank.branch} maxlength={80}/></label>
     <label class="field"><span class="label">UPI ID</span><Input bind:value={form.upi} maxlength={130} autocapitalize="none" placeholder="annexone@okaxis"/></label>
    </div>
    <div class="flex gap-2"><Button type="submit" disabled={busy}><ShieldCheck data-icon="inline-start"/>{busy ? 'Checking…' : 'Save'}</Button><Button type="button" variant="ghost" onclick={() => { editing = false; void load(); }}>Cancel</Button></div>
   </form>
  {/if}

  <div class="flex flex-wrap items-center gap-2 border-t pt-3"><span class="font-medium">Payments</span><span class="label text-sm">{money(received)} received</span>{#if waiting}<Badge class="bg-amber-500 text-white">{waiting} to check</Badge>{/if}<Button size="sm" variant="ghost" class="ml-auto" onclick={load}><RefreshCw data-icon="inline-start"/>Reload</Button></div>
  {#if data.orders.length}<div class="overflow-x-auto rounded-md border"><Table.Root class="w-full min-w-[44rem] text-sm"><thead class="bg-muted text-left"><tr><th class="px-3 py-2 font-medium">Account</th><th class="px-3 py-2 font-medium">Plan</th><th class="px-3 py-2 text-right font-medium">Amount</th><th class="px-3 py-2 font-medium">Paid with</th><th class="px-3 py-2 font-medium">Status</th><th class="px-3 py-2 font-medium">Date</th><th class="px-3 py-2"></th></tr></thead><tbody>
   {#each data.orders as o (o.id)}<tr class="border-t">
    <td class="px-3 py-2"><div class="font-medium">{o.company || '—'}</div><div class="label text-xs">{o.ownerName}</div></td>
    <td class="px-3 py-2">{o.planName}</td>
    <td class="px-3 py-2 text-right tabular-nums">{money(o.amountPaise)}</td>
    <td class="px-3 py-2">{o.method === 'phonepe' ? `PhonePe${o.paid?.mode ? ` · ${o.paid.mode}` : ''}` : 'Bank transfer'}{#if o.ref || o.paid?.ref}<div class="label text-xs">{o.ref || o.paid?.ref}</div>{/if}</td>
    <td class="px-3 py-2"><span class={['rounded-full px-2 py-0.5 text-xs font-medium', tone[o.state]]}>{words[o.state] ?? o.state}</span>{#if o.reason}<div class="label text-xs">{o.reason}</div>{/if}</td>
    <td class="px-3 py-2 whitespace-nowrap">{whenLabel(o.createdAt)}</td>
    <td class="px-3 py-2"><div class="flex justify-end gap-1">
     {#if o.state === 'claimed'}<Button size="sm" disabled={busy} onclick={() => decide(o, { approve: true })}><CircleCheck data-icon="inline-start"/>Approve</Button><Button size="sm" variant="ghost" disabled={busy} onclick={() => { const why = prompt('Why is it turned down? (the owner reads this)') ?? undefined; if (why !== undefined) void decide(o, { reject: why }); }}><CircleX data-icon="inline-start"/>Turn down</Button>
     {:else if o.state === 'pending'}<Button size="sm" variant="outline" disabled={busy} onclick={() => decide(o, { check: true })}><RefreshCw data-icon="inline-start"/>Check</Button>{/if}
    </div></td>
   </tr>{/each}
  </tbody></Table.Root></div>{:else}<p class="label py-4 text-center">No plan payments yet.</p>{/if}
 {:else}<p class="label">Loading…</p>{/if}
</section>
<RootSettlements {locked}/>
