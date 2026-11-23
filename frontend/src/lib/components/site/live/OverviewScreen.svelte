<script lang="ts">
 import { TrendingUp, Coins, HandCoins, TriangleAlert, Check } from '@lucide/svelte';
 import Workspace from './Workspace.svelte';
 import { customers, inr } from './sample';
 // The overview as the owner opens it: today's sales, fine in stock, what customers owe and low stock, the week's sales,
 // and the latest bills. While playing, the bars grow, a payment arrives and the newest bill slides in, over and over.
 let { playing = true }: { playing?: boolean } = $props();
 const tiles: [string, string, string, typeof Coins][] = [
  ['Sales today', '₹4,82,600', '+18% on last Tuesday', TrendingUp],
  ['Fine gold', '2,846.120 g', 'across 14 racks', Coins],
  ['Customers owe', '₹12,40,300', '86.400 g fine too', HandCoins],
  ['Low stock', '6 products', 'Chain 40–50% first', TriangleAlert],
 ];
 const week = [38, 52, 44, 61, 57, 72, 88];
 const days = ['Wed', 'Thu', 'Fri', 'Sat', 'Sun', 'Mon', 'Today'];
 const bills = [['INV-0412', customers[0], '57.853 g', inr(459634), 'Issued'], ['INV-0411', customers[1], '112.410 g', inr(893210), 'Paid'], ['RET-0198', 'Walk-in', '8.120 g', inr(68420), 'Paid'], ['INV-0410', customers[2], '41.006 g', inr(321870), 'Part paid'], ['EST-0077', customers[3], '20.500 g', inr(162300), 'Draft']];
</script>

<Workspace active="Overview" title="Overview">
 <div class={['grid h-full grid-cols-[1fr_330px] gap-4 p-5', playing ? 'play' : '']}>
  <div class="grid min-h-0 content-start gap-4">
   <div class="grid grid-cols-4 gap-3">
    {#each tiles as [label, value, note, Icon], i (label)}<div class="tile grid gap-1 rounded-xl border border-black/[.08] p-3.5" style:--i={i}>
     <span class="flex items-center justify-between text-[12px] text-neutral-500">{label}<Icon class={['size-4', i === 3 ? 'text-red-600' : 'text-neutral-400']}/></span>
     <span class="text-[19px] font-semibold tracking-tight whitespace-nowrap tabular-nums">{value}</span>
     <span class="text-[11px] text-neutral-500">{note}</span>
    </div>{/each}
   </div>
   <div class="grid gap-3 rounded-xl border border-black/[.08] p-4">
    <div class="flex items-baseline justify-between"><b class="text-[14px]">Sales this week</b><span class="text-[12px] text-neutral-500">₹ in lakh · gold</span></div>
    <div class="grid h-[190px] grid-cols-7 items-end gap-4 border-b border-black/10 px-2">
     {#each week as v, i (i)}<div class="grid h-full content-end justify-items-center gap-1"><span class="text-[11px] text-neutral-500 tabular-nums">{(v / 10).toFixed(1)}</span><span class={['bar w-full rounded-t-md', i === 6 ? 'bg-black' : 'bg-neutral-200']} style:--h={`${v * 1.9}px`} style:--i={i}></span></div>{/each}
    </div>
    <div class="grid grid-cols-7 gap-4 px-2 text-center text-[11px] text-neutral-500">{#each days as d (d)}<span>{d}</span>{/each}</div>
   </div>
   <div class="grid grid-cols-3 gap-3 text-[12px]">
    <div class="rounded-xl bg-black p-3.5 text-white"><span class="text-white/60">Gold rate today</span><b class="mt-1 block text-[18px] tabular-nums">₹7,640 <span class="text-[12px] font-normal text-white/60">a gram of fine</span></b></div>
    <div class="rounded-xl border border-black/[.08] p-3.5"><span class="text-neutral-500">Work out with karigars</span><b class="mt-1 block text-[18px] tabular-nums">412.300 g</b></div>
    <div class="rounded-xl border border-black/[.08] p-3.5"><span class="text-neutral-500">Orders due this week</span><b class="mt-1 block text-[18px] tabular-nums">9</b></div>
   </div>
  </div>
  <div class="grid min-h-0 content-start gap-2 rounded-xl border border-black/[.08] p-4">
   <b class="text-[14px]">Latest bills</b>
   <div class="newrow flex items-center gap-2 rounded-lg bg-[#fbf6e6] px-2.5 py-2"><span class="grid size-7 place-items-center rounded-full bg-[#e6c56c] text-[11px] font-semibold">KS</span><span class="min-w-0 flex-1"><b class="block truncate">PAY-0213 · {customers[1]}</b><span class="text-[11px] text-neutral-600">Fine 12.000 g + ₹50,000 received</span></span></div>
   {#each bills as [code, who, fine, amount, status] (code)}<div class="flex items-center gap-2 border-t border-black/[.06] px-1 py-2">
    <span class="min-w-0 flex-1"><b class="block truncate">{code}</b><span class="block truncate text-[11px] text-neutral-500">{who} · {fine}</span></span>
    <span class="text-right"><b class="block tabular-nums">{amount}</b><span class={['text-[11px]', status === 'Paid' ? 'text-emerald-700' : status === 'Draft' ? 'text-neutral-400' : 'text-amber-700']}>{status}</span></span>
   </div>{/each}
  </div>
 </div>
 <div class="toast absolute right-5 bottom-5 flex items-center gap-2.5 rounded-lg bg-black px-4 py-3 text-white shadow-xl"><Check class="size-4 text-[#e6c56c]"/>Payment received from {customers[1]}</div>
</Workspace>

<style>
 .bar { height: var(--h); transform-origin: bottom; }
 .tile, .newrow, .toast { will-change: transform, opacity; }
 .toast { opacity: 0; transform: translateY(16px); }
 .play .bar { animation: grow 1.1s cubic-bezier(.2,.8,.2,1) calc(var(--i) * 90ms) both; }
 .play .tile { animation: rise .7s cubic-bezier(.2,.8,.2,1) calc(var(--i) * 80ms) both; }
 .play .newrow { animation: slot 6s ease-in-out 1.2s infinite both; }
 .play ~ .toast { animation: toast 6s ease-in-out 1.2s infinite both; }
 @keyframes grow { from { transform: scaleY(0.05); } }
 @keyframes rise { from { opacity: 0; transform: translateY(14px); } }
 @keyframes slot { 0% { opacity: 0; transform: translateY(-10px) scale(.97); } 10%, 85% { opacity: 1; transform: none; } 100% { opacity: 1; } }
 @keyframes toast { 0%, 8% { opacity: 0; transform: translateY(16px); } 14%, 60% { opacity: 1; transform: none; } 70%, 100% { opacity: 0; transform: translateY(16px); } }
 @media (prefers-reduced-motion: reduce) { .play .bar, .play .tile, .play .newrow, .play ~ .toast { animation: none; } }
</style>
