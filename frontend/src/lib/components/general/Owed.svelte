<script lang="ts">
 import { owedTone, owedWord } from '$lib/types';
 // A balance owed in two lines: the amount on top in plain black, and under it Receivable (they owe you) in bright green or
 // Payable (you owe them) in bright red. Nil shows alone. suffix follows the amount (" fine"); amount sizes the top line.
 let {value,format,suffix='',amount='',class:cls=''}:{value:number;format:(n:number)=>string;suffix?:string;amount?:string;class?:string}=$props();
</script>
<span class={['inline-grid justify-items-end gap-0.5 leading-tight',cls]}><span class={['font-semibold whitespace-nowrap tabular-nums text-foreground',amount]}>{value?format(Math.abs(value)):'Nil'}{suffix}</span>{#if value}<span class={['text-[11px] font-bold tracking-wide uppercase',owedTone(value)]}>{owedWord(value)}</span>{/if}</span>
