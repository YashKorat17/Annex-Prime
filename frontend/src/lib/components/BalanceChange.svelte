<script lang="ts">
 import { money, grams, owed, owedTone } from '$lib/types';
 // A party's ₹ balance and fine (in the document's metal) before a bill or payment, what it changes, and after.
 // Positive balances are receivable (they owe you); a + change adds to what they owe. The fine shows receivable green, payable red. fine false: an imitation metal, which has none.
 let {beforePaise, afterPaise, beforeFineMg, afterFineMg, metal, entry, wide=false, fine=true}:{beforePaise:number;afterPaise:number;beforeFineMg:number;afterFineMg:number;metal:string;entry:string;wide?:boolean;fine?:boolean}=$props();
 const signed=(v:number,format:(n:number)=>string)=>v>0?`+ ${format(v)}`:v<0?`− ${format(-v)}`:'No change';
 let groups=$derived([{title:`Balance (₹) · ${metal.toLowerCase()}`,before:owed(beforePaise,money),change:signed(afterPaise-beforePaise,money),after:owed(afterPaise,money)},...(fine?[{title:`Fine ${metal.toLowerCase()}`,before:owed(beforeFineMg,grams),change:signed(afterFineMg-beforeFineMg,grams),after:owed(afterFineMg,grams),beforeTone:owedTone(beforeFineMg),afterTone:owedTone(afterFineMg)}]:[])]);
</script>
<div class={['grid gap-3',wide&&'sm:grid-cols-2']}>
 {#each groups as g (g.title)}<dl class="grid gap-1 rounded-md bg-muted px-3 py-2.5 text-sm tabular-nums">
  <dt class="label font-medium tracking-wide uppercase">{g.title}</dt>
  <div class="sum-row"><dt class="text-muted-foreground">Before</dt><dd class={g.beforeTone}>{g.before}</dd></div>
  <div class="sum-row"><dt class="text-muted-foreground">{entry}</dt><dd>{g.change}</dd></div>
  <div class="sum-row border-t pt-1 font-semibold"><dt>After</dt><dd class={g.afterTone}>{g.after}</dd></div>
 </dl>{/each}
</div>
