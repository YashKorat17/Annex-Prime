<script lang="ts">
 import { Check, LoaderCircle, Printer, Tag, ReceiptText, Wallet, Minus, Square, X } from '@lucide/svelte';
 import { billTotal, customers, inr, step } from './sample';
 // AnnexOne Desktop on the PC beside the printers, by its clock t (0 to 1): Instant Print sends the bill, the receipt and a
 // rack label; each job goes from queued to printing to printed, and the bill comes out of the printer, no print dialog.
 let { t = 1 }: { t?: number } = $props();
 const jobs = [
  { icon: ReceiptText, name: 'INV-0412 · Tax invoice', to: 'Counter laser · A4', copies: 'Original, Duplicate', at: 0.08 },
  { icon: Wallet, name: 'PAY-0214 · Payment receipt', to: 'Counter laser · A5', copies: 'Original', at: 0.34 },
  { icon: Tag, name: 'Rack B-2 · Label', to: 'Label printer · 50 × 25 mm', copies: '1 label', at: 0.58 },
 ];
 const state = (at: number) => (t < at ? 'Waiting' : t < at + 0.18 ? 'Printing' : 'Printed');
 let paper = $derived(step(t, 0.12, 0.32));
</script>

<div class="grid size-full grid-cols-[1fr_380px] bg-neutral-100 text-[13px] text-neutral-900">
 <div class="flex flex-col border-r border-black/[.08] bg-white">
  <div class="flex h-9 shrink-0 items-center gap-2 border-b border-black/[.08] px-3"><img src="/brand.svg" alt="" class="size-4"/><span class="text-[12px] font-medium">AnnexOne Desktop · Print queue</span><span class="ml-auto flex gap-3 text-neutral-500"><Minus class="size-3.5"/><Square class="size-3"/><X class="size-3.5"/></span></div>
  <div class="grid content-start gap-3 p-5">
   <div class="flex items-center justify-between"><b class="text-[15px]">Jobs from AnnexOne</b><span class="flex items-center gap-1.5 text-[12px] text-emerald-700"><span class="size-2 rounded-full bg-emerald-600"></span>Signed in · COUNTER-PC</span></div>
   {#each jobs as j (j.name)}{@const s = state(j.at)}<div class={['flex items-center gap-3 rounded-xl border p-3.5 transition-colors', s === 'Printing' ? 'border-black bg-[#fbf6e6]' : 'border-black/[.08]']} style:opacity={t < j.at - 0.04 ? 0.35 : 1}>
    <span class="grid size-9 place-items-center rounded-lg bg-neutral-100"><j.icon class="size-4"/></span>
    <span class="min-w-0 flex-1"><b class="block truncate">{j.name}</b><span class="text-[12px] text-neutral-500">{j.to} · {j.copies}</span></span>
    <span class={['flex items-center gap-1.5 text-[12px] font-medium', s === 'Printed' ? 'text-emerald-700' : s === 'Printing' ? 'text-black' : 'text-neutral-400']}>{#if s === 'Printed'}<Check class="size-4"/>{:else if s === 'Printing'}<LoaderCircle class="size-4 animate-spin"/>{/if}{s}</span>
   </div>{/each}
   <div class="grid grid-cols-3 gap-3 text-[12px]">
    <div class="rounded-xl border border-black/[.08] p-3"><span class="text-neutral-500">Scale on COM3</span><b class="mt-1 block text-[16px] tabular-nums">25.340 g</b><span class="text-emerald-700">Stable</span></div>
    <div class="rounded-xl border border-black/[.08] p-3"><span class="text-neutral-500">Printed today</span><b class="mt-1 block text-[16px] tabular-nums">{48 + jobs.filter(j => state(j.at) === 'Printed').length}</b></div>
    <div class="rounded-xl border border-black/[.08] p-3"><span class="text-neutral-500">Layouts</span><b class="mt-1 block text-[16px]">4 made here</b></div>
   </div>
  </div>
 </div>
 <!-- The printer, and the bill coming out of it. -->
 <div class="relative grid content-start justify-items-center overflow-hidden pt-16">
  <div class="relative w-[270px]">
   <div class="absolute inset-x-6 top-[58px] h-[330px] overflow-hidden">
    <div class="mx-auto w-[210px] rounded-b-sm bg-white p-4 shadow-lg" style:transform={`translateY(${-300 + paper * 300}px)`}>
     <div class="flex items-start gap-2 border-b border-neutral-800 pb-2"><span class="grid size-7 place-items-center rounded bg-black text-[9px] font-bold text-[#e6c56c]">MG</span><span class="flex-1"><b class="block text-[9px]">Mehta Gold &amp; Silver</b><span class="block text-[7px] text-neutral-500">Zaveri Bazaar · GSTIN 27AAAAA0000A1Z5</span></span><b class="text-[8px]">TAX INVOICE</b></div>
     <div class="mt-2 text-[7px] text-neutral-600">Bill to {customers[0]} · INV-0412 · Original</div>
     {#each [['Chain 22K', '23.718 g'], ['Bangles 20K', '27.940 g'], ['Ring 22K', '6.195 g']] as [p, f] (p)}<div class="mt-1.5 flex justify-between border-b border-neutral-100 pb-1 text-[7.5px]"><span>{p}</span><span class="tabular-nums">{f}</span></div>{/each}
     <div class="mt-2 flex justify-between text-[8.5px] font-bold"><span>Amount</span><span class="tabular-nums">{inr(billTotal)}</span></div>
     <div class="mt-3 grid grid-cols-[1fr_auto] items-end gap-2"><span class="text-[6.5px] text-neutral-400">Amount in words, terms and the UPI QR print here as set in Settings → Printing.</span><span class="size-9 bg-[repeating-linear-gradient(90deg,#000_0_2px,#fff_2px_4px),repeating-linear-gradient(#000_0_2px,#fff_2px_4px)] bg-blend-multiply"></span></div>
    </div>
   </div>
   <div class="relative z-10 h-[78px] rounded-2xl bg-gradient-to-b from-neutral-700 to-neutral-900 shadow-2xl"><div class="absolute inset-x-8 bottom-3 h-2 rounded-full bg-black"></div><span class="absolute top-3 left-4 flex items-center gap-1.5 text-[10px] text-white/70"><Printer class="size-3"/>Counter laser</span><span class={['absolute top-3.5 right-4 size-2 rounded-full', paper > 0 && paper < 1 ? 'animate-pulse bg-[#e6c56c]' : 'bg-emerald-500']}></span></div>
  </div>
 </div>
</div>
