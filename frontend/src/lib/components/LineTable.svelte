<script lang="ts">
 import type { Snippet } from 'svelte';
 import { bagRowsLabel, bagsLabel, grams, money, percent, retailLabour, retailRate, touchAsked, type Line } from '$lib/types';
 // A bill's lines as its kind of bill reads them (lineStyle). taxOf: a line's tax as the bill charges it; actions: buttons ending
 // each row; marked: the row being edited. The rack and stock purity show under the name, for the screen only.
 let {lines,style,taxOf=l=>l.taxPaise,actions,marked=-1}:{lines:Line[];style:'full'|'tax'|'retail';taxOf?:(l:Line,i:number)=>number;actions?:Snippet<[number]>;marked?:number}=$props();
 // An imitation metal's lines have no touch (0): they show pieces instead of touch, wastage and fine.
 let noTouch=$derived(lines.length>0&&lines.every(l=>!l.touchBps));
 const where=(l:Line)=>[l.rackName&&`rack ${l.rackName}`,style==='tax'?(l.touchBps?`stock at ${percent(l.touchBps)}`:l.pieces?`${l.pieces} pcs`:''):l.stockTouchBps?`stock at ${percent(l.stockTouchBps)}`:''].filter(Boolean).join(' · ');
 const perGram=(paise:number|undefined)=>`${money(paise??0)}/g`;
</script>
<table class="data-table w-full"><thead><tr>
 {#if style==='tax'}<th>Name</th><th>HSN</th><th class="num">Qty</th><th class="num">Rate</th><th class="num">GST</th><th class="num">Amount</th>
 {:else if style==='retail'}<th>Product</th><th class="num">Qty</th><th class="num">Touch</th><th class="num">Wstg</th><th class="num">Rate</th><th class="num">Labour</th><th class="num">Fine rate</th><th class="num">Amount</th>
 {:else}<th>Product</th><th class="num">Weight</th><th class="num">Bags</th><th class="num">Net</th>{#if noTouch}<th class="num">Pieces</th>{:else}<th class="num">Touch + wstg</th><th class="num">Fine</th>{/if}<th class="num">Rate</th><th class="num">Amount</th>{/if}
 {#if actions}<th></th>{/if}
</tr></thead><tbody>
 {#each lines as l,i}{@const tax=taxOf(l,i)}<tr class={i===marked?'bg-muted':''}>
  <td>{l.label||l.description}{#if l.label}<div class="label">{l.description}</div>{/if}{#if l.note}<div class="label italic">{l.note}</div>{/if}{#if where(l)||style==='full'}<div class="label">{[style==='full'&&(l.hsn?`HSN ${l.hsn}`:l.metal),where(l)].filter(Boolean).join(' · ')}</div>{/if}</td>
  {#if style==='tax'}<td class="tabular-nums">{l.hsn||'—'}</td><td class="num">{grams(l.netWeightMg)}</td><td class="num">{perGram(l.ratePaise)}</td><td class="num">{percent(l.taxBps)}</td><td class="num">{money(l.amountPaise)}{#if tax}<div class="label">+ GST {money(tax)}</div>{/if}</td>
  {:else if style==='retail'}<td class="num">{grams(l.netWeightMg)}</td><td class="num">{percent(l.touchBps)}</td><td class="num">{percent(l.wastageBps)}</td><td class="num">{perGram(retailRate(l))}</td><td class="num">{money(retailLabour(l))}<div class="label">{perGram(l.ratePaise)}</div></td><td class="num">{perGram(l.fineRatePaise)}</td><td class="num">{money(l.amountPaise)}{#if tax}<div class="label">+ GST {money(tax)}</div>{/if}</td>
  {:else}<td class="num">{grams(l.weightMg)}</td><td class="num">{bagsLabel(l)}{#if l.bags.length}<div class="label">{bagRowsLabel(l)}</div>{/if}</td><td class="num">{grams(l.netWeightMg)}</td>{#if noTouch}<td class="num">{l.pieces||'—'}</td>{:else}<td class="num">{touchAsked(l)} + {percent(l.wastageBps)}</td><td class="num">{grams(l.fineMg)}</td>{/if}<td class="num">{l.rateType==='piece'?`${l.pieces} pc × ${money(l.ratePaise)}`:`${money(l.ratePaise)}/kg`}</td><td class="num">{money(l.amountPaise)}{#if tax}<div class="label">+ tax {money(tax)} ({percent(l.taxBps)})</div>{/if}</td>{/if}
  {#if actions}<td class="whitespace-nowrap">{@render actions(i)}</td>{/if}
 </tr>{/each}
</tbody></table>
