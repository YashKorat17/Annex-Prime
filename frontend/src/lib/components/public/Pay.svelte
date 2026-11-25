<script lang="ts">
 import { onMount } from 'svelte';
 import QRCode from 'qrcode';
 import { Ban, Building2, Check, Clock, Copy, Landmark, ShieldCheck, Smartphone, Wallet } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { api, type Reply } from '$lib/api';
  import { money } from '$lib/types';
 // /pay/<token>: a payment link (backend payments.go). The business, the amount and how to pay it: on PhonePe (UPI, cards, net banking)
 // through AnnexOne's gateway when it is on (AnnexOne pays the business its share), or straight into the business's bank account or
 // UPI ID, after which the payer sends the reference so the business can check it. Coming back from PhonePe, the page asks again.
 let { token }: { token: string } = $props();
 type Bank = { name?: string; holder?: string; account: string; ifsc: string; branch?: string };
 type Page = { code: string; amountPaise: number; purpose: string; name: string; status: 'open' | 'claimed' | 'paid' | 'cancelled' | 'expired'; expiresAt: string; createdAt: string; business: { name: string; city?: string; state?: string; phone?: string; gstin?: string }; paid?: { at: string; method: string }; claim?: { at: string; ref: string }; phonepe?: boolean; upi?: { vpa: string; name: string }; bank?: Bank };
 let page = $state<Page | null>(null); let error = $state('');
 let qr = $state(''); let ref = $state(''); let payer = $state(''); let sending = $state(false); let opening = $state(false);
 const mobile = /Android|iPhone|iPad|iPod/i.test(navigator.userAgent);
 async function load() { try { page = (await api<Reply<Page>>(`/public/pay/${encodeURIComponent(token)}`)).data; error = ''; document.title = `Pay ${money(page.amountPaise)} to ${page.business.name}`; } catch (e) { error = (e as Error).message; } }
 onMount(() => { void load(); const t = setInterval(() => { if (document.visibilityState === 'visible' && page && (page.status === 'open' || page.status === 'claimed') && page.phonepe) void load(); }, 15000); return () => clearInterval(t); });
 let upiLink = $derived(page?.upi ? `upi://pay?${new URLSearchParams({ pa: page.upi.vpa, pn: page.upi.name, am: (page.amountPaise / 100).toFixed(2), cu: 'INR', tn: `${page.code}${page.purpose ? ' ' + page.purpose : ''}`.slice(0, 50) }).toString()}` : '');
 $effect(() => { const u = upiLink; if (!u) { qr = ''; return; } void QRCode.toDataURL(u, { width: 360, margin: 1 }).then(x => qr = x); });
 async function copy(text: string, what: string) { try { await navigator.clipboard.writeText(text); toast.success(`${what} copied`); } catch { toast.error('Copying is blocked here; select the text instead.'); } }
 async function claim(e: SubmitEvent) {
  e.preventDefault(); sending = true;
  try { const r = await api<Reply>(`/public/pay/${encodeURIComponent(token)}/claim`, 'POST', { ref: ref.trim(), name: payer.trim() }); toast.success(r.message); await load(); }
  catch (err) { toast.error((err as Error).message); } finally { sending = false; }
 }
 // PhonePe opens on AnnexOne's gateway for this link; the page comes back here when the payment is done.
 async function phonepe() { opening = true; try { const r = await api<Reply<{ redirectUrl: string }>>(`/public/pay/${encodeURIComponent(token)}/phonepe`, 'POST', {}); location.href = r.data.redirectUrl; } catch (e) { toast.error((e as Error).message); opening = false; } }
 const day = (s: string) => new Intl.DateTimeFormat('en-IN', { day: 'numeric', month: 'short', year: 'numeric', hour: 'numeric', minute: '2-digit' }).format(new Date(s));
 const how: Record<string, string> = { phonepe: 'on PhonePe', upi: 'by UPI', bank: 'by bank transfer', cash: 'in cash' };
</script>

<div class="min-h-dvh bg-gradient-to-b from-[#f3effa] via-background to-background px-4 py-8 sm:py-14">
 <div class="mx-auto grid max-w-md gap-4">
  {#if error}<div class="grid justify-items-center gap-2 rounded-2xl border bg-white p-8 text-center shadow-sm"><Ban class="size-8 text-muted-foreground"/><p class="text-lg font-semibold">{error}</p><p class="label text-sm">Ask the business for a new payment link.</p></div>
  {:else if !page}<div class="h-96 animate-pulse rounded-2xl bg-muted"></div>
  {:else}
   {@const p = page}
   <section class="overflow-hidden rounded-2xl border bg-white shadow-sm">
    <header class="flex items-center gap-3 border-b px-5 py-4">
     <span class="grid size-11 place-items-center rounded-xl bg-muted"><Building2 class="size-5"/></span>
     <div class="min-w-0"><p class="truncate font-semibold" translate="no">{p.business.name}</p><p class="label truncate text-xs" translate="no">{[p.business.city, p.business.state].filter(Boolean).join(', ')}{p.business.gstin ? ` · GSTIN ${p.business.gstin}` : ''}</p></div>
    </header>
    <div class="grid gap-1 px-5 pt-6 pb-5 text-center">
     <p class="label text-xs tracking-wide uppercase">{p.status === 'paid' ? 'Paid' : 'Amount to pay'}</p>
     <p class="text-4xl font-semibold tracking-tight tabular-nums">{money(p.amountPaise)}</p>
     {#if p.purpose}<p class="text-sm">{p.purpose}</p>{/if}
     <p class="label text-xs">{p.code}{p.name ? ` · for ${p.name}` : ''}</p>
    </div>

    {#if p.status === 'paid'}
     <div class="grid justify-items-center gap-2 border-t bg-emerald-50 px-5 py-8 text-center">
      <span class="grid size-14 place-items-center rounded-full bg-emerald-600 text-white"><Check class="size-8"/></span>
      <p class="text-lg font-semibold text-emerald-800">Payment received</p>
      {#if p.paid}<p class="text-sm text-emerald-900">Paid {how[p.paid.method] ?? ''} on {day(p.paid.at)}. Thank you.</p>{/if}
     </div>
    {:else if p.status === 'cancelled' || p.status === 'expired'}
     <div class="grid justify-items-center gap-2 border-t bg-muted/50 px-5 py-8 text-center"><Clock class="size-8 text-muted-foreground"/><p class="font-semibold">This link {p.status === 'expired' ? 'has expired' : 'was cancelled'}</p><p class="label text-sm">Ask {p.business.name} for a new one.</p></div>
    {:else}
     <div class="grid gap-4 border-t px-5 py-5">
      {#if p.status === 'claimed' && p.claim}<p class="flex items-start gap-2 rounded-xl bg-amber-50 p-3 text-sm text-amber-900"><Clock class="mt-0.5 size-4 shrink-0"/>You said you paid directly (reference {p.claim.ref}). {p.business.name} confirms it once it reaches them.</p>{/if}
      {#if p.phonepe}
       <button type="button" disabled={opening} onclick={phonepe} class="group grid gap-0.5 rounded-xl bg-[#5f259f] px-5 py-4 text-center text-white shadow-md transition hover:bg-[#4b1d7f] disabled:opacity-70">
        <span class="flex items-center justify-center gap-2 text-lg font-semibold"><Wallet class="size-5"/>{opening ? 'Opening PhonePe…' : `Pay ${money(p.amountPaise)} with PhonePe`}</span>
        <span class="text-xs text-white/80">UPI, debit and credit cards, net banking</span>
       </button>
       {#if p.upi || p.bank}<div class="flex items-center gap-3 text-xs text-muted-foreground"><span class="h-px flex-1 bg-border"></span>or pay directly<span class="h-px flex-1 bg-border"></span></div>{/if}
      {/if}

      {#if p.upi}
       <div class="grid gap-3 rounded-xl border p-4">
        <p class="flex items-center gap-2 font-medium"><Smartphone class="size-4"/>UPI</p>
        <div class="grid justify-items-center gap-2">
         {#if qr}<img src={qr} alt="UPI QR code" class="size-48 rounded-lg border p-1" style="image-rendering:pixelated"/>{/if}
         <p class="label text-center text-xs">Scan with any UPI app: PhonePe, Google Pay, Paytm or your bank’s. The amount fills in.</p>
        </div>
        {#if mobile}<Button href={upiLink} size="lg"><Smartphone data-icon="inline-start"/>Open a UPI app</Button>{/if}
        <div class="flex items-center justify-between gap-2 rounded-lg bg-muted px-3 py-2 text-sm"><span class="truncate font-medium" translate="no">{p.upi.vpa}</span><Button size="sm" variant="ghost" onclick={() => copy(p.upi!.vpa, 'UPI ID')}><Copy data-icon="inline-start"/>Copy</Button></div>
       </div>
      {/if}

      {#if p.bank}
       <div class="grid gap-2 rounded-xl border p-4 text-sm">
        <p class="flex items-center gap-2 font-medium"><Landmark class="size-4"/>Bank transfer (NEFT, IMPS, RTGS)</p>
        <dl class="grid gap-1.5">
         {#if p.bank.holder}<div class="flex justify-between gap-3"><dt class="label">Account name</dt><dd class="text-right font-medium" translate="no">{p.bank.holder}</dd></div>{/if}
         <div class="flex items-center justify-between gap-3"><dt class="label">Account number</dt><dd class="flex items-center gap-1 font-medium tabular-nums" translate="no">{p.bank.account}<button type="button" class="rounded p-1 hover:bg-muted" aria-label="Copy account number" onclick={() => copy(p.bank!.account, 'Account number')}><Copy class="size-3.5"/></button></dd></div>
         <div class="flex items-center justify-between gap-3"><dt class="label">IFSC</dt><dd class="flex items-center gap-1 font-medium" translate="no">{p.bank.ifsc}<button type="button" class="rounded p-1 hover:bg-muted" aria-label="Copy IFSC" onclick={() => copy(p.bank!.ifsc, 'IFSC')}><Copy class="size-3.5"/></button></dd></div>
         {#if p.bank.name}<div class="flex justify-between gap-3"><dt class="label">Bank</dt><dd class="text-right" translate="no">{p.bank.name}{p.bank.branch ? `, ${p.bank.branch}` : ''}</dd></div>{/if}
        </dl>
       </div>
      {/if}

      {#if p.upi || p.bank}
       <form class="grid gap-2 rounded-xl border border-dashed p-4" onsubmit={claim}>
        <p class="text-sm font-medium">Paid directly? Tell {p.business.name}</p>
        <Input bind:value={ref} required minlength={6} maxlength={40} placeholder="UTR or UPI reference number" aria-label="Payment reference"/>
        <Input bind:value={payer} maxlength={100} placeholder="Your name (optional)" aria-label="Your name"/>
        <Button type="submit" variant="outline" disabled={sending || ref.trim().length < 6}>{sending ? 'Sending…' : 'I have paid'}</Button>
       </form>
      {/if}
      <p class="label text-center text-xs">Open until {day(p.expiresAt)}</p>
     </div>
    {/if}
   </section>
   <p class="label flex items-center justify-center gap-1.5 text-xs"><ShieldCheck class="size-3.5"/>Payment request by {p.business.name} on AnnexOne{p.phonepe ? ' · payments by PhonePe' : ''}</p>
  {/if}
 </div>
</div>
