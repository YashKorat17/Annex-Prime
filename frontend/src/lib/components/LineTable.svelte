<script lang="ts">
 import type { Snippet } from 'svelte';
 import { money, percent, retailLabour, retailRate, shownUnit, touchAsked, unitRate, unitWeight, type Line, type WeightUnit } from '$lib/types';
 // A bill's lines as its kind of bill reads them (lineStyle). taxOf: a line's tax as the bill charges it; actions: buttons ending
 // each row; marked: the row being edited. The rack and stock purity show under the name, for the screen only.
 // unit: the bill's metal's (Settings → Metals): weight lines show their weights in it and their rate per it; blank is the metal
 // the app is in. Retail and With Tax lines are priced by the gram, so they show grams.
 let {lines,style,taxOf=l=>l.taxPaise,actions,marked=-1,unit}:{lines:Line[];style:'full'|'tax'|'retail';taxOf?:(l:Line,i:number)=>number;actions?:Snippet<[number]>;marked?:number;unit?:WeightUnit}=$props();
 let u=$derived(unit??shownUnit());
 const w=(mg:number)=>unitWeight(mg,u);
 const g=(mg:number)=>unitWeight(mg,'g');
 // An imitation metal's lines have no touch (0): they show pieces instead of touch, wastage and fine.
 let noTouch=$derived(lines.length>0&&lines.every(l=>!l.touchBps));
 // A metal counted in pieces (General): lines with no weight leave the weight columns out.
 let noWeight=$derived(noTouch&&lines.every(l=>!l.weightMg));
 const where=(l:Line)=>[l.rackName&&`rack ${l.rackName}`,style==='tax'?(l.touchBps?`stock at ${percent(l.touchBps)}`:l.pieces?`${l.pieces} pcs`:''):l.stockTouchBps?`stock at ${percent(l.stockTouchBps)}`:''].filter(Boolean).join(' · ');
 const perGram=(paise:number|undefined)=>`${money(paise??0)}/g`;
</script>
<table class="data-table w-full"><thead><tr>
 {#if style==='tax'}<th>Name</th><th>HSN</th><th class="num">{noWeight?'Pieces':'Qty'}</th><th class="num">Rate</th><th class="num">GST</th><th class="num">Amount</th>
 {:else if style==='retail'}<th>Product</th><th class="num">Qty</th><th class="num">Touch</th><th class="num">Wstg</th><th class="num">Rate</th><th class="num">Labour</th><th class="num">Fine rate</th><th class="num">Amount</th>
 {:else}<th>Product</th>{#if !noWeight}<th class="num">Weight</th><th class="num">Bags</th><th class="num">Net</th>{/if}{#if noTouch}<th class="num">Pieces</th>{:else}<th class="num">Touch + wstg</th><th class="num">Fine</th>{/if}<th class="num">Rate</th><th class="num">Amount</th>{/if}
 {#if actions}<th></th>{/if}
</tr></thead><tbody>
 {#each lines as l,i}{@const tax=taxOf(l,i)}<tr class={i===marked?'bg-muted':''}>
  <td>{l.label||l.description}{#if l.label}<div class="label">{l.description}</div>{/if}{#if l.note}<div class="label italic">{l.note}</div>{/if}{#if where(l)||style==='full'}<div class="label">{[style==='full'&&(l.hsn?`HSN ${l.hsn}`:l.metal),where(l)].filter(Boolean).join(' · ')}</div>{/if}</td>
  {#if style==='tax'}<td class="tabular-nums">{l.hsn||'—'}</td><td class="num">{noWeight?l.pieces:g(l.netWeightMg)}</td><td class="num">{noWeight?`${money(l.ratePaise)}/pc`:perGram(l.ratePaise)}</td><td class="num">{percent(l.taxBps)}</td><td class="num">{money(l.amountPaise)}{#if tax}<div class="label">+ GST {money(tax)}</div>{/if}</td>
  {:else if style==='retail'}<td class="num">{g(l.netWeightMg)}</td><td class="num">{percent(l.touchBps)}</td><td class="num">{percent(l.wastageBps)}</td><td class="num">{perGram(retailRate(l))}</td><td class="num">{money(retailLabour(l))}<div class="label">{perGram(l.ratePaise)}</div></td><td class="num">{perGram(l.fineRatePaise)}</td><td class="num">{money(l.amountPaise)}{#if tax}<div class="label">+ GST {money(tax)}</div>{/if}</td>
  {:else}{#if !noWeight}<td class="num">{w(l.weightMg)}</td><td class="num">{l.bagCount?`${l.bagCount} bag${l.bagCount>1?'s':''} · ${w(l.bagWeightMg)}`:'—'}{#if l.bags.length}<div class="label">{l.bags.map(b=>`${b.count} × ${w(b.bagWeightMg)}`).join(' + ')}</div>{/if}</td><td class="num">{w(l.netWeightMg)}</td>{/if}{#if noTouch}<td class="num">{l.pieces||'—'}</td>{:else}<td class="num">{touchAsked(l)} + {percent(l.wastageBps)}</td><td class="num">{w(l.fineMg)}</td>{/if}<td class="num">{l.rateType==='piece'?`${l.pieces} pc × ${money(l.ratePaise)}`:unitRate(l.ratePaise,u)}</td><td class="num">{money(l.amountPaise)}{#if tax}<div class="label">+ tax {money(tax)} ({percent(l.taxBps)})</div>{/if}</td>{/if}
  {#if actions}<td class="whitespace-nowrap">{@render actions(i)}</td>{/if}
 </tr>{/each}
</tbody></table>
