<script lang="ts">
 import { money, grams } from '$lib/types';
 import Owed from './Owed.svelte';
 // A party's ₹ balance and fine (in the document's metal) before a bill or payment, what it changes, and after.
 // Positive balances are receivable (they owe you); a + change adds to what they owe. Before and after show the amount in black with
 // Receivable in green or Payable in red under it (Owed). fine false: an imitation metal, which has none.
 let {beforePaise, afterPaise, beforeFineMg, afterFineMg, metal, entry, wide=false, fine=true}:{beforePaise:number;afterPaise:number;beforeFineMg:number;afterFineMg:number;metal:string;entry:string;wide?:boolean;fine?:boolean}=$props();
 const signed=(v:number,format:(n:number)=>string)=>v>0?`+ ${format(v)}`:v<0?`− ${format(-v)}`:'No change';
 let groups=$derived([{title:`Balance (₹) · ${metal.toLowerCase()}`,format:money,before:beforePaise,change:signed(afterPaise-beforePaise,money),after:afterPaise},...(fine?[{title:`Fine ${metal.toLowerCase()}`,format:grams,before:beforeFineMg,change:signed(afterFineMg-beforeFineMg,grams),after:afterFineMg}]:[])]);
</script>
<div class={['grid gap-3',wide&&'sm:grid-cols-2']}>
 {#each groups as g (g.title)}<dl class="grid gap-1 rounded-md bg-muted px-3 py-2.5 text-sm tabular-nums">
  <dt class="label font-medium tracking-wide uppercase">{g.title}</dt>
  <div class="sum-row items-start"><dt class="text-muted-foreground">Before</dt><dd><Owed value={g.before} format={g.format}/></dd></div>
  <div class="sum-row"><dt class="text-muted-foreground">{entry}</dt><dd>{g.change}</dd></div>
  <div class="sum-row items-start border-t pt-1 font-semibold"><dt>After</dt><dd><Owed value={g.after} format={g.format}/></dd></div>
 </dl>{/each}
</div>
