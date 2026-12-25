<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import type { Snippet } from 'svelte';
 import { BadgeCheck } from '@lucide/svelte';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { bagWeight, money, percent, retailLabour, retailRate, retailUnitLabel, shownUnit, touchAsked, unitRate, unitWeight, type Line, type WeightUnit } from '$lib/types';
 // A bill's lines as its kind of bill reads them (lineStyle). taxOf: a line's tax as the bill charges it; actions: buttons ending
 // each row; marked: the row being edited. The rack and stock purity show under the name, for the screen only.
 // unit: the bill's metal's (Settings → Metals): weight lines show their weights in it and their rate per it; blank is the metal
 // the app is in. Retail and With Tax lines are priced by the gram, so they show grams.
 // selected: the rows ticked for a change to many at once (a column of tick boxes shows only when it is given).
 // saved: whether a line's product is in the company's products (v1.83): those lines show a green tick badge before the name, on the bill form
 // only, so a name that was only typed is told apart.
 // warn: a line with no wastage or no rate shows that cell in red (the bill can still be saved).
 let {lines,style,taxOf=l=>l.taxPaise,actions,marked=-1,unit,selected=$bindable(),warn=false,saved}:{lines:Line[];style:'full'|'tax'|'retail';taxOf?:(l:Line,i:number)=>number;actions?:Snippet<[number]>;marked?:number;unit?:WeightUnit;selected?:number[];warn?:boolean;saved?:(l:Line)=>boolean}=$props();
 const tick=(i:number,on:boolean)=>{if(!selected)return;selected=on?[...new Set([...selected,i])].sort((a,b)=>a-b):selected.filter(x=>x!==i)};
 const tickAll=(on:boolean)=>{if(selected)selected=on?lines.map((_,i)=>i):[]};
 const red=(empty:boolean)=>warn&&empty?'text-destructive font-semibold':'';
 let u=$derived(unit??shownUnit());
 const w=(mg:number)=>unitWeight(mg,u);
 const g=(mg:number)=>unitWeight(mg,'g');
 // An imitation metal's lines (General) have no touch (0): they show pieces instead of touch, wastage and fine, and have no bags.
 let noTouch=$derived(lines.length>0&&lines.every(l=>!l.touchBps));
 // A metal counted in pieces (General): lines with no weight leave the weight columns out.
 let noWeight=$derived(noTouch&&lines.every(l=>!l.weightMg));
 // No line has bags: the Bags column stays out, leaving the room to the weights and the amount.
 let noBags=$derived(lines.every(l=>!l.bagCount&&!l.bags?.length));
 const where=(l:Line)=>[l.rackName&&`rack ${l.rackName}`,style==='tax'?(l.touchBps?`stock at ${percent(l.touchBps)}`:l.pieces?`${l.pieces} pcs`:''):l.stockTouchBps?`stock at ${percent(l.stockTouchBps)}`:''].filter(Boolean).join(' · ');
 const perGram=(paise:number|undefined)=>`${money(paise??0)}/g`;
</script>
<Table.Root class="data-table w-full"><thead><tr>
 {#if selected}<th class="w-8"><Checkbox aria-label="Select every line" checked={lines.length>0&&selected.length===lines.length} indeterminate={selected.length>0&&selected.length<lines.length} onCheckedChange={v=>tickAll(v)}/></th>{/if}
 {#if style==='tax'}<th>Name</th><th>HSN</th><th class="num">{noWeight?'Pieces':'Qty'}</th><th class="num">Rate</th><th class="num">GST</th><th class="num">Amount</th>
 {:else if style==='retail'}<th>Product</th><th class="num">Qty</th><th class="num">Touch</th><th class="num">Wstg</th><th class="num">Rate</th><th class="num">Labour / price</th><th class="num">Fine rate</th><th class="num">Amount</th>
 {:else}<th>Product</th>{#if !noWeight}<th class="num">Weight</th>{/if}{#if !noTouch}{#if !noBags}<th class="num">Bags</th>{/if}<th class="num">Net</th>{/if}{#if noTouch}<th class="num">Pieces</th>{:else}<th class="num">Touch + wstg</th><th class="num">Fine</th>{/if}<th class="num">Rate</th><th class="num">Amount</th>{/if}
 {#if actions}<th></th>{/if}
</tr></thead><tbody>
 {#each lines as l,i}{const tax=$derived(taxOf(l,i))}<tr class={i===marked||selected?.includes(i)?'bg-muted':''}>
  {#if selected}<td><Checkbox aria-label={`Select line ${i+1}, ${l.description}`} checked={selected.includes(i)} onCheckedChange={v=>tick(i,v)}/></td>{/if}
  <td>{#if saved?.(l)}<span class="mr-1.5 inline-block align-text-bottom" role="img" aria-label="Saved in your products" title="Saved in your products"><BadgeCheck class="size-4 fill-emerald-600 stroke-white"/></span>{/if}{l.label||l.description}{#if l.label}<div class="label">{l.description}</div>{/if}{#if l.note}<div class="label italic">{l.note}</div>{/if}{#if where(l)||style==='full'}<div class="label">{[style==='full'&&(l.hsn?`HSN ${l.hsn}`:l.metal),where(l)].filter(Boolean).join(' · ')}</div>{/if}{#if l.rangeRemoveCount}<div class="label">Removes {l.rangeRemoveCount} barcode{l.rangeRemoveCount===1?'':'s'} from range</div>{/if}</td>
  {#if style==='tax'}<td class="tabular-nums">{l.hsn||'—'}</td><td class="num">{noWeight?l.pieces:g(l.netWeightMg)}</td><td class={['num',red(!l.ratePaise)]}>{noWeight?`${money(l.ratePaise)}/pc`:perGram(l.ratePaise)}</td><td class="num">{percent(l.taxBps)}</td><td class="num">{money(l.amountPaise)}{#if tax}<div class="label">+ GST {money(tax)}</div>{/if}</td>
  {:else if style==='retail'}<td class="num">{g(l.netWeightMg)}</td><td class="num">{percent(l.touchBps)}</td><td class={['num',red(!l.wastageBps)]}>{percent(l.wastageBps)}</td><td class="num">{l.retailUnit==='fixed'?'—':perGram(retailRate(l))}</td><td class={['num',red(!l.ratePaise)]}>{money(retailLabour(l))}<div class="label">{l.retailUnit?`${l.pieces} × ${money(l.ratePaise)}/${retailUnitLabel(l.retailUnit)}`:perGram(l.ratePaise)}</div></td><td class="num">{perGram(l.fineRatePaise)}</td><td class="num">{money(l.amountPaise)}{#if tax}<div class="label">+ GST {money(tax)}</div>{/if}</td>
  {:else}{#if !noWeight}<td class="num">{noTouch&&!l.weightMg?'—':w(l.weightMg)}</td>{/if}{#if !noTouch}{#if !noBags}<td class="num">{l.bagCount?`${l.bagCount} bag${l.bagCount>1?'s':''} · ${bagWeight(l.bagWeightMg,u)}`:'—'}{#if l.bags.length}<div class="label">{l.bags.map(b=>`${b.count} × ${bagWeight(b.bagWeightMg,u)}`).join(' + ')}</div>{/if}</td>{/if}<td class="num">{w(l.netWeightMg)}</td>{/if}{#if noTouch}<td class="num">{l.pieces||'—'}</td>{:else}<td class="num">{touchAsked(l)} + <span class={red(!l.wastageBps)}>{percent(l.wastageBps)}</span></td><td class="num">{w(l.fineMg)}</td>{/if}<td class={['num',red(!l.ratePaise)]}>{l.rateType==='piece'?`${l.pieces} pc × ${money(l.ratePaise)}`:unitRate(l.ratePaise,u)}</td><td class="num">{money(l.amountPaise)}{#if tax}<div class="label">+ tax {money(tax)} ({percent(l.taxBps)})</div>{/if}</td>{/if}
  {#if actions}<td class="whitespace-nowrap">{@render actions(i)}</td>{/if}
 </tr>{/each}
</tbody></Table.Root>
