<script lang="ts">
 import { Check, Printer, Save, ScanLine } from '@lucide/svelte';
 import Workspace from './Workspace.svelte';
 import { lines, fineTotal, labour, metalValue, gst, billTotal, rate, customers, inr, g3, step, typed } from './sample';
 // A new invoice made as it is at the counter, by its clock t (0 to 1): the customer is picked (F4), three lines are typed in
 // with weight, touch and wastage, each line's fine works itself out, the totals count up, and it saves.
 let { t = 1 }: { t?: number } = $props();
 let who = $derived(typed(customers[0], step(t, 0.02, 0.12)));
 // Each line takes a fifth of the clock: product, then weight, touch and wastage, then its fine.
 let rows = $derived(lines.map((l, i) => { const a = 0.14 + i * 0.2; return { ...l, k: step(t, a, a + 0.05), w: step(t, a + 0.04, a + 0.1), tw: step(t, a + 0.09, a + 0.14), f: step(t, a + 0.13, a + 0.18) }; }));
 let sum = $derived(step(t, 0.74, 0.88));
 let saved = $derived(t >= 0.92);
 let cursor = $derived(rows.findIndex(r => r.f < 1));
</script>

<Workspace active="Invoices" title="New invoice" action="">
 <div class="grid h-full grid-cols-[1fr_300px] gap-4 p-5">
  <div class="grid min-h-0 content-start gap-3">
   <div class="grid grid-cols-[1.4fr_1fr_1fr] gap-3">
    <div class="grid gap-1"><span class="text-[11px] text-neutral-500">Customer <kbd class="text-neutral-400">F4</kbd></span><span class={['flex h-9 items-center rounded-md border px-3', t < 0.12 && t > 0.01 ? 'border-black ring-2 ring-black/10' : 'border-black/15']}>{who}{#if t < 0.12 && t > 0.01}<span class="caret"></span>{/if}</span></div>
    <div class="grid gap-1"><span class="text-[11px] text-neutral-500">Invoice</span><span class="flex h-9 items-center rounded-md border border-black/15 px-3 tabular-nums">INV-0412</span></div>
    <div class="grid gap-1"><span class="text-[11px] text-neutral-500">Date</span><span class="flex h-9 items-center rounded-md border border-black/15 px-3">24 Nov 2026</span></div>
   </div>
   {#if who.length === customers[0].length}<p class="text-[11px] text-neutral-500">Balance ₹0 · 4.220 g fine · credit limit 500 g, 4% used</p>{/if}
   <div class="overflow-hidden rounded-xl border border-black/[.08]">
    <div class="grid grid-cols-[1.5fr_.6fr_1fr_.8fr_.8fr_1fr_.9fr] gap-2 bg-neutral-50 px-3 py-2 text-[11px] font-medium text-neutral-500"><span>Product <kbd class="font-normal">F2</kbd></span><span>Rack</span><span class="text-right">Net weight</span><span class="text-right">Touch</span><span class="text-right">Wastage</span><span class="text-right">Fine</span><span class="text-right">Labour</span></div>
    {#each rows as r, i (r.product)}<div class={['grid grid-cols-[1.5fr_.6fr_1fr_.8fr_.8fr_1fr_.9fr] items-center gap-2 border-t border-black/[.06] px-3 py-2.5 tabular-nums transition-colors', i === cursor && r.k > 0 ? 'bg-[#fbf6e6]' : '']} style:opacity={r.k > 0 ? 1 : 0.25}>
     <span class="font-medium">{typed(r.product, r.k)}{#if i === cursor && r.k > 0 && r.k < 1}<span class="caret"></span>{/if}</span>
     <span class="text-neutral-500">{r.k >= 1 ? r.rack : ''}</span>
     <span class="text-right">{r.w > 0 ? g3(r.weight * r.w) : ''}</span>
     <span class="text-right">{r.tw > 0 ? (r.touch * r.tw).toFixed(2) : ''}</span>
     <span class="text-right">{r.tw > 0 ? (r.wastage * r.tw).toFixed(2) : ''}</span>
     <span class={['text-right font-semibold', r.f > 0 && r.f < 1 ? 'text-[#a07a1f]' : '']}>{r.f > 0 ? `${g3(r.fine * r.f)} g` : ''}</span>
     <span class="text-right">{r.f > 0 ? inr(r.labour * r.f) : ''}</span>
    </div>{/each}
    <div class="flex items-center gap-2 border-t border-black/[.06] px-3 py-2.5 text-neutral-400"><ScanLine class="size-4"/>Scan a tag or type a product · Enter adds the line</div>
   </div>
   <div class="flex gap-2 text-[12px] text-neutral-500"><span class="rounded-md border border-black/10 px-2 py-1">Fine = net weight × (touch + wastage) ÷ 100</span><span class="rounded-md border border-black/10 px-2 py-1">Rate {inr(rate)} a gram of fine</span></div>
  </div>
  <div class="grid content-start gap-3">
   <div class="grid gap-2 rounded-xl border border-black/[.08] p-4 tabular-nums">
    <b class="text-[14px]">Totals</b>
    <div class="flex justify-between"><span class="text-neutral-500">Fine</span><b>{g3(fineTotal * sum)} g</b></div>
    <div class="flex justify-between"><span class="text-neutral-500">Metal at the rate</span><span>{inr(metalValue * sum)}</span></div>
    <div class="flex justify-between"><span class="text-neutral-500">Labour</span><span>{inr(labour * sum)}</span></div>
    <div class="flex justify-between"><span class="text-neutral-500">CGST 1.5% + SGST 1.5%</span><span>{inr(gst * sum)}</span></div>
    <div class="mt-1 flex items-baseline justify-between border-t border-black/10 pt-2"><span class="font-medium">Amount</span><b class="text-[22px] tracking-tight">{inr(billTotal * sum)}</b></div>
   </div>
   <div class={['flex h-10 items-center justify-center gap-2 rounded-md font-medium transition-colors', saved ? 'bg-emerald-700 text-white' : t > 0.88 ? 'bg-black text-white ring-4 ring-black/15' : 'bg-black text-white']}>{#if saved}<Check class="size-4"/>Saved{:else}<Save class="size-4"/>Save <kbd class="text-[10px] opacity-60">Alt S</kbd>{/if}</div>
   <div class="flex h-10 items-center justify-center gap-2 rounded-md border border-black/15 font-medium"><Printer class="size-4"/>Save &amp; Instant Print</div>
  </div>
 </div>
 {#if saved}<div class="pop absolute right-5 bottom-5 flex items-center gap-2.5 rounded-lg bg-black px-4 py-3 text-white shadow-xl"><Check class="size-4 text-[#e6c56c]"/>Invoice INV-0412 saved · stock and {customers[0]}'s balance moved</div>{/if}
</Workspace>

<style>
 .caret { display: inline-block; width: 1.5px; height: 1em; margin-left: 1px; vertical-align: -2px; background: #000; animation: blink 0.9s steps(1) infinite; }
 @keyframes blink { 50% { opacity: 0; } }
 .pop { animation: pop .4s cubic-bezier(.2,.8,.2,1) both; }
 @keyframes pop { from { opacity: 0; transform: translateY(14px) scale(.97); } }
</style>
