<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import type { Snippet } from 'svelte';
 import { BadgeCheck, FlaskConical } from '@lucide/svelte';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { needPlaces, placeName, points } from '$lib/touch.svelte';
 import { rateUnits } from '$lib/rateunit.svelte';
 import { bagWeight, gramRatePaise, gramRateText, money, moneyRate, percent, retailLabour, retailRate, retailRateMilli, retailUnitLabel, shownUnit, touchAsked, unitRate, unitWeight, type Line, type WeightUnit } from '$lib/types';
 // A bill's lines as its kind of bill reads them (lineStyle). taxOf: a line's tax as the bill charges it; actions: buttons ending
 // each row; marked: the row being edited. The rack and stock purity show under the name, for the screen only.
 // unit: the bill's metal's (Settings → Metals): weight lines show their weights in it and their rate per it; blank is the metal
 // the app is in. Retail and With Tax lines are priced by the gram, so they show grams.
 // selected: the rows ticked for a change to many at once (a column of tick boxes shows only when it is given).
 // saved: whether a line's product is in the company's products (v1.83): those lines show a green tick badge before the name, on the bill form
 // only, so a name that was only typed is told apart.
 // warn: a line with no wastage or no rate shows that cell in red (the bill can still be saved).
 // touched: the bill's metal has a purity, so a line without one is waiting for it and is not an imitation metal's.
 let {lines,style,taxOf=l=>l.taxPaise,actions,marked=-1,unit,selected=$bindable(),warn=false,saved,touched=false}:{lines:Line[];style:'full'|'tax'|'retail';taxOf?:(l:Line,i:number)=>number;actions?:Snippet<[number]>;marked?:number;unit?:WeightUnit;selected?:number[];warn?:boolean;saved?:(l:Line)=>boolean;touched?:boolean}=$props();
 const tick=(i:number,on:boolean)=>{if(!selected)return;selected=on?[...new Set([...selected,i])].sort((a,b)=>a-b):selected.filter(x=>x!==i)};
 const tickAll=(on:boolean)=>{if(selected)selected=on?lines.map((_,i)=>i):[]};
 const red=(empty:boolean)=>warn&&empty?'text-destructive font-semibold':'';
 let u=$derived(unit??shownUnit());
 const w=(mg:number)=>unitWeight(mg,u);
 const g=(mg:number)=>unitWeight(mg,'g');
 // An imitation metal's lines (General) have no touch (0): they show pieces instead of touch, wastage and fine, and have no bags.
 let noTouch=$derived(!touched&&lines.length>0&&lines.every(l=>!l.touchBps));
 // A line given for purity says at which place its samples are, or what each found.
 $effect(()=>{if(lines.some(l=>l.tests?.length))void needPlaces().catch(()=>{/* the samples show without their place's name */})});
 // A metal counted in pieces (General): lines with no weight leave the weight columns out.
 let noWeight=$derived(noTouch&&lines.every(l=>!l.weightMg));
 // No line has bags: the Bags column stays out, leaving the room to the weights and the amount.
 let noBags=$derived(lines.every(l=>!l.bagCount&&!l.bags?.length));
 const where=(l:Line)=>[l.rackName&&`rack ${l.rackName}`,style==='tax'?(l.touchBps?`stock at ${percent(l.touchBps)}`:l.pieces?`${l.pieces} pcs`:''):l.stockTouchBps?`stock at ${percent(l.stockTouchBps)}`:l.stockPlusBps?`stock at its purity ${points(l.stockPlusBps)}`:''].filter(Boolean).join(' · ');
 // Rates read per the unit chosen in the rate boxes, as on the bill's PDF (rateunit.svelte.ts); weights keep the bill's own.
 // A rate that was typed reads whole to its third decimal; what a gram of a retail line costs is worked out, and keeps two a gram.
 const perGram=(paise:number|undefined,milli?:number)=>`${gramRateText(rateUnits.g,paise,milli)}/${rateUnits.g}`;
 const retailGram=(l:Line)=>`${money(gramRatePaise(rateUnits.g,retailRate(l),retailRateMilli(l)))}/${rateUnits.g}`;
 const noRate=(l:Line)=>!l.ratePaise&&!l.rateMilli;
</script>
<Table.Root class="data-table w-full"><thead><tr>
 {#if selected}<th class="w-8"><Checkbox aria-label="Select every line" checked={lines.length>0&&selected.length===lines.length} indeterminate={selected.length>0&&selected.length<lines.length} onCheckedChange={v=>tickAll(v)}/></th>{/if}
 {#if style==='tax'}<th>Name</th><th>HSN</th><th class="num">{noWeight?'Pieces':'Net weight'}</th><th class="num">Rate</th><th class="num">GST</th><th class="num">Amount</th>
 {:else if style==='retail'}<th>Product</th><th class="num">Net weight</th><th class="num">Purity</th><th class="num">Wstg</th><th class="num">Rate</th><th class="num">Labour / price</th><th class="num">Fine rate</th><th class="num">Amount</th>
 {:else}<th>Product</th>{#if !noWeight}<th class="num">Weight</th>{/if}{#if !noTouch}{#if !noBags}<th class="num">Bags</th>{/if}<th class="num">Net weight</th>{/if}{#if noTouch}<th class="num">Pieces</th>{:else}<th class="num">Purity + wstg</th><th class="num">Fine</th>{/if}<th class="num">Rate</th><th class="num">Amount</th>{/if}
 {#if actions}<th></th>{/if}
</tr></thead><tbody>
 {#each lines as l,i}{const tax=$derived(taxOf(l,i))}<tr class={i===marked||selected?.includes(i)?'bg-muted':''}>
  {#if selected}<td><Checkbox aria-label={`Select line ${i+1}, ${l.description}`} checked={selected.includes(i)} onCheckedChange={v=>tick(i,v)}/></td>{/if}
  <td>{#if saved?.(l)}<span class="mr-1.5 inline-block align-text-bottom" role="img" aria-label="Saved in your products" title="Saved in your products"><BadgeCheck class="size-4 fill-emerald-600 stroke-white"/></span>{/if}{l.label||l.description}{#if l.label}<div class="label">{l.description}</div>{/if}{#if l.note}<div class="label italic">{l.note}</div>{/if}{#if where(l)||style==='full'}<div class="label">{[style==='full'&&(l.hsn?`HSN ${l.hsn}`:l.metal),where(l)].filter(Boolean).join(' · ')}</div>{/if}{#if l.rangeRemoveCount}<div class="label">Removes {l.rangeRemoveCount} barcode{l.rangeRemoveCount===1?'':'s'} from range</div>{/if}{#if l.tests?.length}<div class="mt-1 flex flex-wrap gap-1">{#each l.tests as t,n (t.id||n)}<span class={['inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium whitespace-nowrap tabular-nums',t.done?'bg-emerald-500/15 text-emerald-700':'bg-amber-500/15 text-amber-800']} title={`${g(t.weightMg)} taken ${t.before?'before':'after'} the invoice’s weight`}><FlaskConical class="size-3 shrink-0"/><span translate="no">{placeName(t.placeId)}</span>{#if t.done}<span>{t.touchBps?percent(t.touchBps):'No purity'}</span>{:else}<span>Waiting</span>{/if}</span>{/each}</div>{/if}</td>
  {#if style==='tax'}<td class="tabular-nums">{l.hsn||'—'}</td><td class="num">{noWeight?l.pieces:g(l.netWeightMg)}</td><td class={['num',red(noRate(l))]}>{noWeight||(!l.netWeightMg&&l.pieces)?`${moneyRate(l.ratePaise,l.rateMilli)}/pc`:perGram(l.ratePaise,l.rateMilli)}</td><td class="num">{percent(l.taxBps)}</td><td class="num">{money(l.amountPaise)}{#if tax}<div class="label">+ GST {money(tax)}</div>{/if}</td>
  {:else if style==='retail'}<td class="num">{g(l.netWeightMg)}</td><td class="num">{percent(l.touchBps)}</td><td class={['num',red(!l.wastageBps)]}>{percent(l.wastageBps)}</td><td class="num">{l.retailUnit==='fixed'?'—':retailGram(l)}</td><td class={['num',red(noRate(l))]}>{money(retailLabour(l))}<div class="label">{l.retailUnit?`${l.pieces} × ${moneyRate(l.ratePaise,l.rateMilli)}/${retailUnitLabel(l.retailUnit)}`:perGram(l.ratePaise,l.rateMilli)}</div></td><td class="num">{perGram(l.fineRatePaise,l.fineRateMilli)}</td><td class="num">{money(l.amountPaise)}{#if tax}<div class="label">+ GST {money(tax)}</div>{/if}</td>
  {:else}{#if !noWeight}<td class="num">{noTouch&&!l.weightMg?'—':w(l.weightMg)}</td>{/if}{#if !noTouch}{#if !noBags}<td class="num">{l.bagCount?`${l.bagCount} bag${l.bagCount>1?'s':''} · ${bagWeight(l.bagWeightMg,u)}`:'—'}{#if l.bags.length}<div class="label">{l.bags.map(b=>`${b.count} × ${bagWeight(b.bagWeightMg,u)}`).join(' + ')}</div>{/if}</td>{/if}<td class="num">{w(l.netWeightMg)}</td>{/if}{#if noTouch}<td class="num">{l.pieces||'—'}</td>{:else}<td class="num">{#if l.touchBps}{touchAsked(l)}{:else}<span class="font-medium text-amber-800">No purity yet</span>{/if} + <span class={red(!l.wastageBps)}>{percent(l.wastageBps)}</span></td><td class="num">{w(l.fineMg)}</td>{/if}<td class={['num',red(noRate(l))]}>{l.rateType==='piece'?`${l.pieces} pc × ${moneyRate(l.ratePaise,l.rateMilli)}`:unitRate(l.ratePaise,rateUnits[u])}</td><td class="num">{money(l.amountPaise)}{#if tax}<div class="label">+ tax {money(tax)} ({percent(l.taxBps)})</div>{/if}</td>{/if}
  {#if actions}<td class="whitespace-nowrap">{@render actions(i)}</td>{/if}
 </tr>{/each}
</tbody></Table.Root>
