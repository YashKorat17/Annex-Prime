<script lang="ts">
 import { Banknote, Check, Coins, Scissors, Smartphone } from '@lucide/svelte';
 import Workspace from './Workspace.svelte';
 import { billTotal, cash, upi, cutFine, cutValue, rate, customers, inr, g3, step } from './sample';
 // The bill paid as a gold customer pays: cash, UPI, and the rest as a fine cut at the day's rate, by its clock t (0 to 1).
 // Each row lands in turn and the balance runs down to nothing.
 let { t = 1 }: { t?: number } = $props();
 let a = $derived(step(t, 0.08, 0.26)), b = $derived(step(t, 0.3, 0.48)), c = $derived(step(t, 0.52, 0.74));
 let paid = $derived(cash * a + upi * b + cutValue * c);
 let left = $derived(Math.max(0, billTotal - paid));
 let done = $derived(t >= 0.82);
 const rows = $derived([
  { icon: Banknote, label: 'Cash', note: 'Counter', value: inr(cash * a), k: a },
  { icon: Smartphone, label: 'UPI', note: 'mehta@okaxis', value: inr(upi * b), k: b },
  { icon: Scissors, label: 'Fine cut', note: `${g3(cutFine * c)} g at ${inr(rate)} a gram`, value: inr(cutValue * c), k: c },
 ]);
</script>

<Workspace active="Payments" title="Record payment" action="">
 <div class="grid h-full grid-cols-[1fr_320px] gap-4 p-5">
  <div class="grid content-start gap-3">
   <div class="flex items-center gap-3 rounded-xl border border-black/[.08] p-4"><span class="grid size-10 place-items-center rounded-full bg-neutral-100 font-semibold">RB</span><span class="flex-1"><b class="block text-[15px]">{customers[0]}</b><span class="text-[12px] text-neutral-500">Against INV-0412 · {inr(billTotal)} due</span></span><span class="rounded-full border border-black/10 px-2.5 py-1 text-[12px]">Received</span></div>
   <div class="overflow-hidden rounded-xl border border-black/[.08]">
    {#each rows as r, i (r.label)}<div class="flex items-center gap-3 border-black/[.06] px-4 py-3.5 not-first:border-t" style:opacity={0.3 + r.k * 0.7}>
     <span class={['grid size-9 place-items-center rounded-lg transition-colors', r.k >= 1 ? 'bg-black text-white' : 'bg-neutral-100']}><r.icon class="size-4"/></span>
     <span class="flex-1"><b class="block">{r.label}</b><span class="text-[12px] text-neutral-500 tabular-nums">{r.note}</span></span>
     <b class="text-[16px] tabular-nums">{r.value}</b>
     <kbd class="w-12 text-right text-[10px] text-neutral-400">Alt {i + 1}</kbd>
    </div>{/each}
   </div>
   <div class="grid grid-cols-2 gap-3 text-[12px]">
    <div class="rounded-xl border border-black/[.08] p-3.5"><span class="text-neutral-500">Fine moved to metal stock</span><b class="mt-1 flex items-center gap-1.5 text-[16px] tabular-nums"><Coins class="size-4 text-[#b8902f]"/>{g3(cutFine * c)} g</b></div>
    <div class="rounded-xl border border-black/[.08] p-3.5"><span class="text-neutral-500">Statement line</span><b class="mt-1 block text-[16px]">PAY-0214 · today</b></div>
   </div>
  </div>
  <div class="grid content-start gap-3">
   <div class="grid gap-2 rounded-xl bg-black p-5 text-white tabular-nums">
    <span class="text-white/60">Balance after this payment</span>
    <b class="text-[34px] leading-none tracking-tight">{inr(left)}</b>
    <div class="mt-2 h-2 overflow-hidden rounded-full bg-white/15"><div class="h-full rounded-full bg-[#e6c56c]" style:width={`${(paid / billTotal) * 100}%`}></div></div>
    <span class="text-[12px] text-white/60">{inr(paid)} of {inr(billTotal)} paid</span>
   </div>
   <div class={['flex h-10 items-center justify-center gap-2 rounded-md font-medium', done ? 'bg-emerald-700 text-white' : 'bg-black text-white']}>{#if done}<Check class="size-4"/>Bill settled{:else}Record payment <kbd class="text-[10px] opacity-60">Alt S</kbd>{/if}</div>
  </div>
 </div>
</Workspace>
