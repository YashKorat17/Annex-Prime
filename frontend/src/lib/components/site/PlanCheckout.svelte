<script module lang="ts">
 export type PlanOrder = { id: string; planId: string; planName: string; amountPaise: number; days: number; method: string; state: 'pending' | 'claimed' | 'paid' | 'failed' | 'rejected'; ref?: string; reason?: string; endsAt?: string; createdAt: string };
 export type PayInfo = { phonepe: boolean; sandbox: boolean; bank?: { name?: string; holder?: string; account: string; ifsc: string; branch?: string }; upi?: string; owner: boolean; orders: PlanOrder[] };
</script>
<script lang="ts">
 import QRCode from 'qrcode';
 import { CalendarRange, Check, CircleAlert, Copy, Landmark, LoaderCircle, Lock, ShieldCheck, Smartphone, Wallet } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import * as Dialog from '$lib/components/ui/dialog';
 import { api, type Reply } from '$lib/api';
 import { planPrice, planTerm, type SitePlan } from '$lib/sitedata';
 import { money } from '$lib/types';
 // Buying a plan (backend payments.go): a summary of what it opens and until when, then how to pay. PhonePe (UPI, cards, net
 // banking) opens PhonePe's own payment page and comes back to /plans?order=…, where the page asks how it went (PlanOrderStatus);
 // a bank transfer or UPI payment to AnnexOne's account takes the transfer's reference, and AnnexOne starts the plan once it has it.
 let { plan, info, features, close, renewing = false, endsAt }: { plan: SitePlan; info: PayInfo; features: number; close: () => void; renewing?: boolean; endsAt?: string } = $props();
 let method = $state<'phonepe' | 'bank'>(info.phonepe ? 'phonepe' : 'bank');
 let ref = $state(''); let busy = $state(false); let qr = $state('');
 let direct = $derived(!!info.bank?.account || !!info.upi);
 // A renewal starts where the plan ends now; a new plan starts today.
 let from = $derived(renewing && endsAt && new Date(endsAt) > new Date() ? new Date(endsAt) : new Date());
 let to = $derived(plan.days ? new Date(from.getTime() + plan.days * 86400000) : null);
 const day = (d: Date) => new Intl.DateTimeFormat('en-IN', { day: 'numeric', month: 'short', year: 'numeric' }).format(d);
 let upiLink = $derived(info.upi ? `upi://pay?${new URLSearchParams({ pa: info.upi, pn: 'AnnexOne', am: (plan.pricePaise / 100).toFixed(2), cu: 'INR', tn: `AnnexOne ${plan.name}`.slice(0, 50) })}` : '');
 $effect(() => { const u = upiLink; if (u && method === 'bank') void QRCode.toDataURL(u, { width: 300, margin: 1 }).then(x => qr = x); });
 async function pay() {
  busy = true;
  try {
   const r = await api<Reply<{ order: PlanOrder; redirectUrl?: string }>>(`/plans/${plan.id}/buy`, 'POST', { method, ref: ref.trim() });
   if (r.data.redirectUrl) { location.href = r.data.redirectUrl; return; }
   toast.success(r.message); close();
  } catch (e) { toast.error((e as Error).message); } finally { busy = false; }
 }
 async function copy(text: string) { try { await navigator.clipboard.writeText(text); toast.success('Copied'); } catch { toast.error('Copying is blocked in this browser.'); } }
</script>

<Dialog.Root open onOpenChange={o => { if (!o) close(); }}>
 <Dialog.Content class="max-h-[94dvh] gap-0 overflow-y-auto p-0 sm:max-w-3xl">
  <div class="grid md:grid-cols-[minmax(0,1fr)_minmax(0,1.15fr)]">
   <!-- What is bought. -->
   <aside class="grid content-start gap-5 bg-[#0b0b0f] p-6 text-white sm:p-8 md:rounded-l-lg">
    <Dialog.Header class="text-left"><p class="text-xs tracking-[0.2em] text-white/60 uppercase">{renewing ? 'Renew' : 'Upgrade to'}</p><Dialog.Title class="text-2xl font-semibold text-white">{plan.name}</Dialog.Title>{#if plan.about}<Dialog.Description class="text-white/70">{plan.about}</Dialog.Description>{/if}</Dialog.Header>
    <p class="flex items-baseline gap-2"><span class="text-4xl font-semibold tracking-tight tabular-nums">{planPrice(plan)}</span><span class="text-sm text-white/60">for {planTerm(plan.days)}</span></p>
    <ul class="grid gap-2 text-sm text-white/85">
     <li class="flex items-center gap-2"><Check class="size-4 text-emerald-400"/>{plan.features.length} of {features} parts of AnnexOne</li>
     <li class="flex items-center gap-2"><Check class="size-4 text-emerald-400"/>{plan.maxUsers ? `${plan.maxUsers} team member${plan.maxUsers === 1 ? '' : 's'} besides you` : 'Any number of team members'}</li>
     <li class="flex items-center gap-2"><Check class="size-4 text-emerald-400"/>Every company on your account</li>
    </ul>
    <div class="grid gap-1 rounded-xl bg-white/5 p-4 text-sm">
     <span class="flex items-center gap-2 text-white/60"><CalendarRange class="size-4"/>Period</span>
     <span class="font-medium">{day(from)} → {to ? day(to) : 'no end date'}</span>
     {#if renewing && from > new Date()}<span class="text-xs text-white/60">Added after the days left on your plan.</span>{/if}
    </div>
    <div class="mt-auto grid gap-1 border-t border-white/10 pt-4 text-sm"><div class="flex justify-between"><span class="text-white/60">Total</span><span class="text-lg font-semibold tabular-nums">{money(plan.pricePaise)}</span></div><span class="text-xs text-white/50">Prices in Indian rupees, as listed on the Plans page.</span></div>
   </aside>

   <!-- How it is paid. -->
   <div class="grid content-start gap-4 p-6 sm:p-8">
    <p class="font-semibold">Pay with</p>
    <div class="grid gap-2" role="radiogroup" aria-label="Pay with">
     {#if info.phonepe}
      <label class={['flex cursor-pointer items-start gap-3 rounded-xl border-2 p-4 transition', method === 'phonepe' ? 'border-[#5f259f] bg-[#5f259f]/5' : 'border-border hover:border-muted-foreground/40']}>
       <input type="radio" name="pay-with" value="phonepe" bind:group={method} class="sr-only"/>
       <span class="grid size-10 shrink-0 place-items-center rounded-lg bg-[#5f259f] text-white"><Wallet class="size-5"/></span>
       <span class="grid gap-0.5"><span class="flex items-center gap-2 font-semibold">PhonePe<span class="rounded-full bg-emerald-100 px-2 py-0.5 text-[11px] font-medium text-emerald-800">Recommended</span></span><span class="label text-sm">UPI, debit and credit cards, net banking. Your plan starts the moment it is paid.</span>{#if info.sandbox}<span class="text-xs text-amber-700">Test mode: PhonePe’s sandbox takes no real money.</span>{/if}</span>
       <span class={['ml-auto grid size-5 shrink-0 place-items-center rounded-full border-2', method === 'phonepe' ? 'border-[#5f259f] bg-[#5f259f]' : 'border-muted-foreground/40']}>{#if method === 'phonepe'}<span class="size-2 rounded-full bg-white"></span>{/if}</span>
      </label>
     {/if}
     {#if direct}
      <label class={['flex cursor-pointer items-start gap-3 rounded-xl border-2 p-4 transition', method === 'bank' ? 'border-foreground bg-muted/40' : 'border-border hover:border-muted-foreground/40']}>
       <input type="radio" name="pay-with" value="bank" bind:group={method} class="sr-only"/>
       <span class="grid size-10 shrink-0 place-items-center rounded-lg bg-muted"><Landmark class="size-5"/></span>
       <span class="grid gap-0.5"><span class="font-semibold">Bank transfer or UPI</span><span class="label text-sm">Pay AnnexOne’s account directly, then give the reference. Starts once AnnexOne sees it.</span></span>
       <span class={['ml-auto grid size-5 shrink-0 place-items-center rounded-full border-2', method === 'bank' ? 'border-foreground bg-foreground' : 'border-muted-foreground/40']}>{#if method === 'bank'}<span class="size-2 rounded-full bg-white"></span>{/if}</span>
      </label>
     {/if}
    </div>

    {#if method === 'bank' && direct}
     <div class="grid gap-3 rounded-xl border p-4 text-sm">
      {#if info.upi}<div class="flex items-center gap-4">{#if qr}<img src={qr} alt="UPI QR code" class="size-28 rounded-lg border p-1" style="image-rendering:pixelated"/>{/if}<div class="grid min-w-0 gap-1"><span class="label flex items-center gap-1.5 text-xs"><Smartphone class="size-3.5"/>UPI</span><span class="flex items-center gap-1 font-medium break-all" translate="no">{info.upi}<button type="button" class="rounded p-1 hover:bg-muted" aria-label="Copy UPI ID" onclick={() => copy(info.upi!)}><Copy class="size-3.5"/></button></span><span class="label text-xs">Scan with any UPI app; the amount fills in.</span></div></div>{/if}
      {#if info.bank?.account}<dl class="grid gap-1 border-t pt-3">{#if info.bank.holder}<div class="flex justify-between gap-2"><dt class="label">Account name</dt><dd class="font-medium" translate="no">{info.bank.holder}</dd></div>{/if}<div class="flex justify-between gap-2"><dt class="label">Account number</dt><dd class="flex items-center gap-1 font-medium tabular-nums">{info.bank.account}<button type="button" class="rounded p-1 hover:bg-muted" aria-label="Copy account number" onclick={() => copy(info.bank!.account)}><Copy class="size-3.5"/></button></dd></div><div class="flex justify-between gap-2"><dt class="label">IFSC</dt><dd class="font-medium">{info.bank.ifsc}</dd></div>{#if info.bank.name}<div class="flex justify-between gap-2"><dt class="label">Bank</dt><dd>{info.bank.name}</dd></div>{/if}</dl>{/if}
      <label class="field"><span class="label">Reference (UTR) of your payment</span><Input bind:value={ref} maxlength={40} placeholder="e.g. 4321 0987 6543"/></label>
     </div>
    {/if}

    {#if !info.owner}<p class="flex items-start gap-2 rounded-lg bg-amber-50 p-3 text-sm text-amber-900"><CircleAlert class="mt-0.5 size-4 shrink-0"/>Only the account’s owner buys a plan; every company and team member on it share it.</p>{/if}
    <Button size="lg" class={method === 'phonepe' ? 'h-12 bg-[#5f259f] text-base hover:bg-[#4b1d7f]' : 'h-12 text-base'} disabled={busy || !info.owner || (method === 'bank' && ref.trim().length < 6)} onclick={pay}>
     {#if busy}<LoaderCircle class="animate-spin" data-icon="inline-start"/>{method === 'phonepe' ? 'Opening PhonePe…' : 'Sending…'}{:else if method === 'phonepe'}<Lock data-icon="inline-start"/>Pay {money(plan.pricePaise)} securely{:else}I have paid {money(plan.pricePaise)}{/if}
    </Button>
    <p class="label flex items-center justify-center gap-1.5 text-center text-xs"><ShieldCheck class="size-3.5"/>{method === 'phonepe' ? 'You pay on PhonePe’s own page; AnnexOne never sees your card or UPI PIN.' : 'AnnexOne checks the transfer and starts your plan; you get a notice.'}</p>
   </div>
  </div>
 </Dialog.Content>
</Dialog.Root>
