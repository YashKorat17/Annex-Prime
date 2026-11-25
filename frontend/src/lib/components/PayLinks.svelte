<script lang="ts">
 import QRCode from 'qrcode';
 import { Ban, CircleCheck, Copy, ExternalLink, IndianRupee, Landmark, MessageCircle, Plus, QrCode, RefreshCw, Settings2, Wallet } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Badge } from '$lib/components/ui/badge';
 import * as Alert from '$lib/components/ui/alert';
 import * as Dialog from '$lib/components/ui/dialog';
 import Combobox from './Combobox.svelte';
 import TableMenu from './TableMenu.svelte';
 import { api, type Reply } from '$lib/api';
 import { money, whenLabel } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Links → Payment links (backend payments.go): ask a customer for an amount with a link to AnnexOne's payment page, /pay/<token>.
 // The money goes straight to the business: its bank account or UPI ID from Settings → Business (needed first), or through its own
 // PhonePe gateway (Settings → Payments), which settles into its own account and marks the link Paid by itself. A customer who paid
 // directly sends the reference; the business checks its bank and marks the link paid.
 let { store }: { store: WorkspaceStore } = $props();
 type PayLink = { id: string; token: string; code: string; amountPaise: number; purpose: string; customerId?: string; name: string; phone?: string; email?: string; expiresAt: string; status: 'open' | 'claimed' | 'paid' | 'cancelled' | 'expired'; gateway: boolean; phonepeUrl?: string; paid?: { at: string; method: string; ref?: string; mode?: string; by?: string }; claim?: { at: string; ref: string; name?: string }; byName: string; createdAt: string };
 type Gateway = { gateway: { clientId: string; set: boolean; live: boolean }; bank?: { account: string; ifsc: string; name?: string; holder?: string }; upi?: string };
 let links = $state<PayLink[]>([]); let loading = $state(true); let error = $state(''); let busy = $state(false);
 let setup = $state<Gateway | null>(null);
 async function load() { try { links = (await api<Reply<PayLink[]>>('/paylinks')).data; error = ''; } catch (e) { error = (e as Error).message; } finally { loading = false; } }
 $effect(() => { void store.changes.paylinks; void load(); });
 $effect(() => { void store.company.id; api<Reply<Gateway>>('/payment-gateway').then(r => setup = r.data).catch(() => setup = null); });
 let direct = $derived(!!setup && (!!setup.upi || !!setup.bank?.account));
 let canSetUp = $derived(store.user?.role === 'owner' || store.user?.role === 'admin');
 const url = (l: PayLink) => `${location.origin}/pay/${l.token}`;
 const tone: Record<PayLink['status'], string> = { open: 'border-sky-300 text-sky-800', claimed: 'border-amber-300 bg-amber-50 text-amber-900', paid: 'border-emerald-300 bg-emerald-50 text-emerald-800', cancelled: 'text-muted-foreground', expired: 'text-muted-foreground' };
 const words: Record<PayLink['status'], string> = { open: 'Waiting', claimed: 'Paid directly?', paid: 'Paid', cancelled: 'Cancelled', expired: 'Expired' };
 const how: Record<string, string> = { phonepe: 'PhonePe', upi: 'UPI', bank: 'Bank transfer', cash: 'Cash' };
 let paidTotal = $derived(links.filter(l => l.status === 'paid').reduce((s, l) => s + l.amountPaise, 0));
 let waitingTotal = $derived(links.filter(l => l.status === 'open' || l.status === 'claimed').reduce((s, l) => s + l.amountPaise, 0));

 // A new link.
 let making = $state(false);
 let form = $state({ customerId: '', name: '', phone: '', email: '', rupees: undefined as number | undefined, purpose: '', days: 7, notify: true });
 let customers = $derived(store.records.filter(r => r.kind === 'customers').map(c => ({ value: c.id, label: c.name, hint: c.phones[0] || c.code, text: [c.name, c.businessName, c.code, ...c.phones].join(' ') })));
 $effect(() => { const id = form.customerId; if (!id) return; const c = store.records.find(r => r.id === id); if (c) { form.name = c.name; form.phone = c.phones[0] ?? ''; form.email = c.email ?? ''; } });
 function start() { form = { customerId: '', name: '', phone: '', email: '', rupees: undefined, purpose: '', days: 7, notify: true }; making = true; }
 async function make(e: SubmitEvent) {
  e.preventDefault(); busy = true;
  try { const r = await api<Reply<PayLink>>('/paylinks', 'POST', { customerId: form.customerId, name: form.name.trim(), phone: form.phone, email: form.email.trim(), amountPaise: Math.round((form.rupees || 0) * 100), purpose: form.purpose.trim(), days: Number(form.days) || 7, notify: form.notify }); toast.success(r.message); making = false; await load(); shared = r.data; }
  catch (err) { toast.error((err as Error).message); } finally { busy = false; }
 }
 // Sharing a link: its address, a QR code and a WhatsApp message.
 let shared = $state<PayLink | null>(null); let code = $state('');
 $effect(() => { const l = shared; if (!l) { code = ''; return; } void QRCode.toDataURL(url(l), { width: 320, margin: 2 }).then(x => code = x); });
 const message = (l: PayLink) => `${store.company.name} asks you to pay ${money(l.amountPaise)}${l.purpose ? ` for ${l.purpose}` : ''}.\nPay here: ${url(l)}`;
 const whatsapp = (l: PayLink) => `https://wa.me/${l.phone ? '91' + l.phone : ''}?text=${encodeURIComponent(message(l))}`;
 async function copy(text: string, what = 'Link copied') { try { await navigator.clipboard.writeText(text); toast.success(what); } catch { toast.error('Copying is blocked in this browser.'); } }
 async function act(l: PayLink, what: 'check' | 'cancel') { busy = true; try { const r = await api<Reply>(`/paylinks/${l.id}/${what}`, 'POST', {}); toast.success(r.message); await load(); } catch (e) { toast.error((e as Error).message); } finally { busy = false; } }
 // Marking a link paid: the money reached the business directly.
 let marking = $state<PayLink | null>(null); let method = $state<'upi' | 'bank' | 'cash'>('upi'); let ref = $state('');
 function startMark(l: PayLink) { marking = l; method = 'upi'; ref = l.claim?.ref ?? ''; }
 async function markPaid() { const l = marking; if (!l) return; busy = true; try { const r = await api<Reply>(`/paylinks/${l.id}/paid`, 'POST', { method, ref: ref.trim() }); toast.success(r.message); marking = null; await load(); } catch (e) { toast.error((e as Error).message); } finally { busy = false; } }
 const menu = (l: PayLink) => [{ label: 'Copy link', icon: Copy, run: () => copy(url(l)) }, { label: 'Share', icon: QrCode, run: () => shared = l }, { label: 'Open', icon: ExternalLink, run: () => window.open(url(l), '_blank', 'noopener') }, ...(l.status === 'open' || l.status === 'claimed' ? [{ label: 'Mark paid', icon: CircleCheck, separator: true, run: () => startMark(l) }, ...(l.gateway ? [{ label: 'Check with PhonePe', icon: RefreshCw, run: () => act(l, 'check') }] : []), { label: 'Cancel link', icon: Ban, danger: true, run: () => act(l, 'cancel') }] : [])];
</script>

<div class="grid gap-3">
 {#if setup && !direct}
  <Alert.Root><Landmark/><Alert.Title>First add where payments go</Alert.Title><Alert.Description><p>Payment links pay straight into your bank account or UPI ID. Add them under Settings → Business{setup.gateway.set ? '' : ', and connect PhonePe under Settings → Payments to take cards and net banking too'}.</p>{#if canSetUp}<div class="mt-2 flex gap-2"><Button size="sm" href="/settings?tab=business">Add bank account</Button><Button size="sm" variant="outline" href="/settings?tab=payments">Payment settings</Button></div>{/if}</Alert.Description></Alert.Root>
 {/if}
 <div class="grid gap-3 sm:grid-cols-3">
  <div class="grid gap-0.5 rounded-lg border bg-white px-4 py-3"><span class="label text-xs">Received</span><span class="text-xl font-semibold tabular-nums">{money(paidTotal)}</span></div>
  <div class="grid gap-0.5 rounded-lg border bg-white px-4 py-3"><span class="label text-xs">Waiting</span><span class="text-xl font-semibold tabular-nums">{money(waitingTotal)}</span></div>
  <div class="flex items-center gap-3 rounded-lg border bg-white px-4 py-3"><span class={['grid size-9 shrink-0 place-items-center rounded-lg', setup?.gateway.set ? 'bg-[#5f259f] text-white' : 'bg-muted']}><Wallet class="size-4"/></span><span class="grid min-w-0 gap-0.5"><span class="text-sm font-medium">{setup?.gateway.set ? `PhonePe ${setup.gateway.live ? 'live' : 'sandbox'}` : 'Direct payments'}</span><span class="label truncate text-xs">{setup?.gateway.set ? 'UPI, cards, net banking' : 'UPI and bank transfer'}</span></span>{#if canSetUp}<Button size="icon" variant="ghost" class="ml-auto" href="/settings?tab=payments" aria-label="Payment settings" title="Payment settings"><Settings2/></Button>{/if}</div>
 </div>
 <div class="flex justify-end"><Button onclick={start} disabled={!direct}><Plus data-icon="inline-start"/>New payment link</Button></div>
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
 <TableMenu rows={links} {menu} class="overflow-x-auto rounded-lg border px-2">{#if links.length}<table class="data-table w-full"><thead><tr><th>Link</th><th>For</th><th class="num">Amount</th><th>Status</th><th>Made</th><th class="text-right">Actions</th></tr></thead><tbody>
  {#each links as l, i (l.id)}<tr data-menu={i}>
   <td><div class="font-medium">{l.code}</div><div class="label">{l.purpose || 'Payment'}{l.gateway ? ' · PhonePe' : ''}</div></td>
   <td><div>{l.name || '—'}</div>{#if l.phone}<div class="label">{l.phone}</div>{/if}</td>
   <td class="num font-medium">{money(l.amountPaise)}</td>
   <td><Badge variant="outline" class={tone[l.status]}>{words[l.status]}</Badge>{#if l.paid}<div class="label mt-0.5 text-xs">{how[l.paid.method] ?? l.paid.method}{l.paid.ref ? ` · ${l.paid.ref}` : ''}</div>{:else if l.claim}<div class="label mt-0.5 text-xs">Ref {l.claim.ref}</div>{/if}</td>
   <td class="whitespace-nowrap"><div>{whenLabel(l.createdAt)}</div><div class="label text-xs">{l.status === 'open' ? `Until ${whenLabel(l.expiresAt)}` : l.byName}</div></td>
   <td><div class="flex justify-end gap-1">
    <Button variant="ghost" size="icon" title="Copy link" aria-label={`Copy ${l.code}`} onclick={() => copy(url(l))}><Copy/></Button>
    <Button variant="ghost" size="icon" title="Share" aria-label={`Share ${l.code}`} onclick={() => shared = l}><QrCode/></Button>
    {#if l.status === 'open' || l.status === 'claimed'}
     {#if l.gateway}<Button variant="ghost" size="icon" title="Check with PhonePe" aria-label={`Check ${l.code}`} disabled={busy} onclick={() => act(l, 'check')}><RefreshCw/></Button>{/if}
     <Button variant={l.status === 'claimed' ? 'default' : 'ghost'} size={l.status === 'claimed' ? 'sm' : 'icon'} title="Mark paid" aria-label={`Mark ${l.code} paid`} onclick={() => startMark(l)}><CircleCheck/>{#if l.status === 'claimed'}Mark paid{/if}</Button>
    {/if}
   </div></td>
  </tr>{/each}
 </tbody></table>{:else}<p class="label px-2 py-8 text-center">{loading ? 'Loading…' : 'No payment links yet. Make one to ask a customer for a payment by UPI, bank transfer or PhonePe.'}</p>{/if}</TableMenu>
</div>

<Dialog.Root bind:open={making}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg">
 <Dialog.Header><Dialog.Title class="flex items-center gap-2"><IndianRupee class="size-5"/>New payment link</Dialog.Title><Dialog.Description>{setup?.gateway.set ? 'Paid on PhonePe by UPI, card or net banking, or directly to your bank account and UPI ID.' : 'Paid directly to your bank account and UPI ID. Connect PhonePe in Settings → Payments to take cards and net banking, marked paid by itself.'}</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={make}>
  <div class="field"><span class="label">Customer (optional)</span><Combobox options={customers} bind:value={form.customerId} label="Customer" placeholder="Search customers…"/></div>
  <div class="grid gap-3 sm:grid-cols-2">
   <label class="field"><span class="label">Name</span><Input bind:value={form.name} maxlength={100} placeholder="Who pays"/></label>
   <label class="field"><span class="label">Phone</span><Input bind:value={form.phone} inputmode="tel" maxlength={14} placeholder="98250 00000"/></label>
  </div>
  <div class="grid gap-3 sm:grid-cols-[1fr_8rem]">
   <label class="field"><span class="label">Amount (₹)</span><Input type="number" min="1" max="1000000" step="0.01" required bind:value={form.rupees} class="text-lg font-semibold"/></label>
   <label class="field"><span class="label">Open for (days)</span><Input type="number" min="1" max="30" step="1" bind:value={form.days}/></label>
  </div>
  <label class="field"><span class="label">For (shown to the customer)</span><Input bind:value={form.purpose} maxlength={200} placeholder="Invoice INV-0042, advance for an order…"/></label>
  {#if setup?.gateway.set}<label class="flex items-center gap-2 text-sm"><input type="checkbox" bind:checked={form.notify}/>PhonePe also sends the link by SMS{form.email ? ' and email' : ''}</label>{/if}
  <Button type="submit" disabled={busy || !(form.rupees && form.rupees >= 1)}>{busy ? 'Making…' : `Make link${form.rupees ? ` for ${money(Math.round(form.rupees * 100))}` : ''}`}</Button>
 </form>
</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!shared} onOpenChange={o => { if (!o) shared = null; }}><Dialog.Content class="sm:max-w-sm">{#if shared}{@const l = shared}
 <Dialog.Header><Dialog.Title>{l.code} · {money(l.amountPaise)}</Dialog.Title><Dialog.Description>Send the link, or let the customer scan it.</Dialog.Description></Dialog.Header>
 {#if code}<img src={code} alt={`QR code of ${l.code}`} class="mx-auto w-56"/>{/if}
 <code class="rounded-md bg-muted p-2 text-xs break-all">{url(l)}</code>
 <div class="grid grid-cols-2 gap-2"><Button variant="outline" onclick={() => copy(url(l))}><Copy data-icon="inline-start"/>Copy link</Button><Button href={whatsapp(l)} target="_blank" rel="noopener" class="bg-[#25d366] text-white hover:bg-[#1ebe5b]"><MessageCircle data-icon="inline-start"/>WhatsApp</Button></div>
{/if}</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!marking} onOpenChange={o => { if (!o) marking = null; }}><Dialog.Content class="sm:max-w-md">{#if marking}{@const l = marking}
 <Dialog.Header><Dialog.Title>Mark {l.code} paid?</Dialog.Title><Dialog.Description>Do this once {money(l.amountPaise)} has reached your account.{l.claim ? ` The customer gave the reference ${l.claim.ref}.` : ''}{l.gateway ? ' The PhonePe link closes, so it cannot be paid twice.' : ''}</Dialog.Description></Dialog.Header>
 <div class="flex flex-wrap gap-1.5" role="radiogroup" aria-label="Paid by">{#each [['upi', 'UPI'], ['bank', 'Bank transfer'], ['cash', 'Cash']] as [v, label] (v)}<label class="choice"><input type="radio" class="sr-only" name="paid-by" value={v} bind:group={method}/>{label}</label>{/each}</div>
 <label class="field"><span class="label">Reference (UTR, optional)</span><Input bind:value={ref} maxlength={40}/></label>
 <Button disabled={busy} onclick={markPaid}><CircleCheck data-icon="inline-start"/>Mark paid</Button>
{/if}</Dialog.Content></Dialog.Root>
