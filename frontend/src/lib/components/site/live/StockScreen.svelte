<script lang="ts">
 import { QrCode, TriangleAlert, ShoppingBag, Warehouse } from '@lucide/svelte';
 import Workspace from './Workspace.svelte';
 import { step, g3 } from './sample';
 // The stock room by its clock t (0 to 1): each rack fills to what it holds at each touch, a rack is scanned, and the low
 // stock list ranks what runs out first and makes the order to the vendor.
 let { t = 1 }: { t?: number } = $props();
 const racks = [
  { name: 'A-1', what: 'Rings 22K', g: 186.42, of: 400 }, { name: 'A-2', what: 'Earrings', g: 92.1, of: 300 },
  { name: 'A-3', what: 'Chains 22K', g: 512.8, of: 600 }, { name: 'B-1', what: 'Bangles 20K', g: 640.25, of: 800 },
  { name: 'B-2', what: 'Pendants', g: 38.6, of: 300 }, { name: 'B-3', what: 'Mangalsutra', g: 274.9, of: 450 },
 ];
 const low = [['Chain 40–50%', '82.400 g', '6 days'], ['Pendants 18K', '38.600 g', '9 days'], ['Toe rings', '14 pieces', '12 days']];
 let fill = $derived(step(t, 0.05, 0.4));
 let scan = $derived(t > 0.42 && t < 0.62);
 let listed = $derived(step(t, 0.6, 0.85));
 let ordered = $derived(t >= 0.9);
</script>

<Workspace active="Products" title="Racks and low stock" action="Add stock">
 <div class="grid h-full grid-cols-[1fr_320px] gap-4 p-5">
  <div class="grid grid-cols-3 content-start gap-3">
   {#each racks as r, i (r.name)}<div class={['relative grid gap-2 overflow-hidden rounded-xl border p-3.5 transition-shadow', scan && i === 4 ? 'border-black ring-4 ring-[#e6c56c]/60' : 'border-black/[.08]']}>
    <span class="flex items-center justify-between"><b class="flex items-center gap-1.5"><Warehouse class="size-4 text-neutral-400"/>Rack {r.name}</b><QrCode class="size-4 text-neutral-400"/></span>
    <span class="text-[12px] text-neutral-500">{r.what}</span>
    <b class="text-[18px] tabular-nums">{g3(r.g * fill)} g</b>
    <div class="h-1.5 overflow-hidden rounded-full bg-neutral-100"><div class={['h-full rounded-full', r.g / r.of < 0.2 ? 'bg-red-600' : 'bg-black']} style:width={`${(r.g / r.of) * 100 * fill}%`}></div></div>
    {#if scan && i === 4}<span class="scanline pointer-events-none absolute inset-x-0 top-0 h-10 bg-gradient-to-b from-transparent to-[#e6c56c]/40"></span>{/if}
   </div>{/each}
   <div class="col-span-3 flex items-center gap-2 rounded-xl border border-dashed border-black/20 p-3 text-[12px] text-neutral-500"><QrCode class="size-4"/>{scan ? 'Rack B-2 scanned from the phone · 38.600 g on it, 2 products' : 'Scan a rack’s QR code with a phone to open it here'}</div>
  </div>
  <div class="grid content-start gap-2 rounded-xl border border-black/[.08] p-4">
   <b class="flex items-center gap-2 text-[14px]"><TriangleAlert class="size-4 text-red-600"/>Low stock, soonest first</b>
   {#each low as [name, have, runs], i (name)}<div class="flex items-center gap-2 border-t border-black/[.06] py-2.5" style:opacity={step(listed, i * 0.25, i * 0.25 + 0.5)} style:transform={`translateX(${(1 - step(listed, i * 0.25, i * 0.25 + 0.5)) * 16}px)`}>
    <span class="flex-1"><b class="block">{name}</b><span class="text-[11px] text-neutral-500 tabular-nums">{have} left</span></span><span class="rounded-full bg-red-50 px-2 py-0.5 text-[11px] text-red-700">runs out in {runs}</span>
   </div>{/each}
   <div class={['mt-1 flex h-9 items-center justify-center gap-2 rounded-md font-medium', ordered ? 'bg-emerald-700 text-white' : 'bg-black text-white']}><ShoppingBag class="size-4"/>{ordered ? 'Order made for Shah Chains' : 'Order from the vendor'}</div>
  </div>
 </div>
</Workspace>

<style>
 .scanline { animation: scan 1.1s ease-in-out infinite alternate; }
 @keyframes scan { to { transform: translateY(150px); } }
</style>
