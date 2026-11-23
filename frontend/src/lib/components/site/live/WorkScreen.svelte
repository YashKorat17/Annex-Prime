<script lang="ts">
 import { Clock, Hammer, HardHat, Check } from '@lucide/svelte';
 import Workspace from './Workspace.svelte';
 import { customers, g3, step } from './sample';
 // The workshop by its clock t (0 to 1): metal given to a karigar and brought back, the karigar's balance by the difference, and a
 // customer's job moving through its steps, with a notice when one runs late.
 let { t = 1 }: { t?: number } = $props();
 const given = 120, back = 98.4, wastage = 1.85;
 let k = $derived(step(t, 0.05, 0.4));
 const stages = ['Wax', 'Casting', 'Filing', 'Setting', 'Polish'];
 let stage = $derived(Math.min(stages.length, Math.floor(step(t, 0.35, 0.9) * stages.length + 0.0001)));
 const workers = [['Ramesh Karigar', 'Casting', '19.380 g held'], ['Imran Setter', 'Setting', '4.120 g held'], ['Sunil Polish', 'Polish', 'nothing held']];
</script>

<Workspace active="More apps" title="Works" action="Give work">
 <div class="grid h-full grid-cols-[1fr_330px] gap-4 p-5">
  <div class="grid content-start gap-3">
   <div class="grid grid-cols-3 gap-3 tabular-nums">
    <div class="rounded-xl border border-black/[.08] p-3.5"><span class="text-[12px] text-neutral-500">Given to Ramesh</span><b class="mt-1 block text-[20px]">{g3(given * k)} g</b><span class="text-[11px] text-neutral-500">fine, 22K bars</span></div>
    <div class="rounded-xl border border-black/[.08] p-3.5"><span class="text-[12px] text-neutral-500">Brought back</span><b class="mt-1 block text-[20px]">{g3(back * k)} g</b><span class="text-[11px] text-neutral-500">in 14 pieces</span></div>
    <div class="rounded-xl bg-black p-3.5 text-white"><span class="text-[12px] text-white/60">Still with Ramesh after {wastage}% wastage</span><b class="mt-1 block text-[20px]">{g3((given - back - (given * wastage) / 100) * k)} g</b><span class="text-[11px] text-white/60">by the difference</span></div>
   </div>
   <div class="grid gap-3 rounded-xl border border-black/[.08] p-4">
    <div class="flex items-center justify-between"><b class="text-[14px]">Job · Bridal set for {customers[3]}</b><span class="flex items-center gap-1.5 text-[12px] text-neutral-500"><Clock class="size-3.5"/>Due Friday</span></div>
    <div class="grid grid-cols-5 gap-2">
     {#each stages as s, i (s)}<div class="grid gap-1.5"><div class="h-2 overflow-hidden rounded-full bg-neutral-100"><div class={['h-full rounded-full transition-[width] duration-500', i < stage ? 'w-full bg-black' : i === stage ? 'w-1/2 bg-[#e6c56c]' : 'w-0']}></div></div><span class={['flex items-center gap-1 text-[12px]', i < stage ? 'font-medium' : 'text-neutral-500']}>{#if i < stage}<Check class="size-3"/>{/if}{s}</span></div>{/each}
    </div>
    {#if stage >= 3}<p class="pop rounded-lg bg-[#fbf6e6] px-3 py-2 text-[12px]">Setting usually takes Imran 2 days (learnt from the last 30 jobs): back on Thursday.</p>{/if}
   </div>
   <div class={['flex items-center gap-2 rounded-xl border p-3 text-[12px] transition-opacity', t > 0.7 ? 'border-red-200 bg-red-50 text-red-800 opacity-100' : 'border-transparent opacity-0']}><Clock class="size-4"/>Late: ring resizing with Sunil, due yesterday</div>
  </div>
  <div class="grid content-start gap-2 rounded-xl border border-black/[.08] p-4">
   <b class="flex items-center gap-2 text-[14px]"><HardHat class="size-4"/>Karigars</b>
   {#each workers as [name, doing, has], i (name)}<div class="flex items-center gap-2 border-t border-black/[.06] py-2.5"><span class="grid size-8 place-items-center rounded-full bg-neutral-100"><Hammer class="size-4"/></span><span class="flex-1"><b class="block">{name}</b><span class="text-[11px] text-neutral-500">{doing} · {has}</span></span><span class={['text-[11px]', i === 0 ? 'text-amber-700' : 'text-neutral-500']}>{i === 0 ? 'Pay slip due' : 'Settled'}</span></div>{/each}
  </div>
 </div>
</Workspace>

<style>
 .pop { animation: pop .4s cubic-bezier(.2,.8,.2,1) both; }
 @keyframes pop { from { opacity: 0; transform: translateY(8px); } }
</style>
