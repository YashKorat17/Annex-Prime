<script lang="ts">
 import { CalendarHeart, Newspaper, Repeat, TrendingDown, TrendingUp, Activity } from '@lucide/svelte';
 import * as Table from '$lib/components/ui/table';
 import { Badge } from '$lib/components/ui/badge';
 import { Button } from '$lib/components/ui/button';
 import { fit } from '$lib/fit';
 import { api, type Reply } from '$lib/api';
 import { dateLabel, grams, money, percent } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Statistics → Deep Dive (Rust deepdive.rs): repeat orders, MCX price against demand, festivals, trending categories and
 // the news, as the server worked them out in the background and kept them. The page only reads them; the news is the
 // last 3 days', scored by what each word has meant for the next day's MCX move.
 type RepeatLine={party:string;href:string;productId:string;product:string;touchBps:number;orders:number;first:string;last:string;gapDays:number;steadyBps:number;next:string;dueIn:number;usualMg:number;status:string};
 type TouchRepeat={touchBps:number;parties:number;repeatParties:number;gapDays:number;weightMg:number};
 type Bucket={name:string;days:number;perDayMg:number;ratio:number};
 type ProductPrice={productId:string;product:string;fallingX:number;risingX:number;weightMg:number};
 type Festival={id:string;name:string;next:string;daysAway:number;from:number;to:number;uplift:number;seen:number;years:string[];basePerDayMg:number;expectMg:number};
 type Trend={category:string;ratio:number;lastMg:number;bills:number};
 type NewsItem={title:string;src:string;link:string;region:string;topic:string;day:string;score:number;mood:string};
 type NewsWord={word:string;weight:number;seen:number};
 type DD={metal:string;at:string;measure:string;
  repeats:{parties:number;repeatParties:number;gapDays:number;lines:RepeatLine[];touches:TouchRepeat[];fallingGapX:number;risingGapX:number;priced:number};
  price:{ready:boolean;sym:string;days:number;buckets:Bucket[];elasticity:number;corr:number;weeks:number;dipX:number;dips:number;nowChangeBps:number;nowBucket:string;nowRatio:number;lastClosePaise:number;lastDay:string;products:ProductPrice[];note:string};
  festivals:Festival[];trending:Trend[];
  news?:{sym:string;at:string;days:number;score:number;mood:string;demand:string;items:NewsItem[];upWords:NewsWord[];downWords:NewsWord[];hitRate:number;checked:number}|null};
 let {store}:{store:WorkspaceStore}=$props();
 let dd=$state<DD|null>(null);let failed=$state('');let loading=$state(false);
 $effect(()=>{const m=store.metal;let gone=false;loading=true;failed='';
  api<Reply<DD>>(`/ai/deepdive?metal=${encodeURIComponent(m)}`).then(r=>{if(!gone)dd=r.data}).catch(e=>{if(!gone)failed=(e as Error).message}).finally(()=>{if(!gone)loading=false});
  return()=>{gone=true}});
 const few=10;let all=$state<Record<string,boolean>>({});
 const cap=<T,>(k:string,list:T[])=>all[k]?list:list.slice(0,few);
 // Fine on gold and silver, weight on an imitation metal.
 const w=(mg:number)=>grams(Math.round(mg));
 const x=(v:number)=>`${v.toFixed(2)}×`;
 const pct=(v:number)=>`${v>=0?'+':''}${Math.round(v*100)}%`;
 const bucketName:Record<string,string>={fell:'After MCX fell 2%+ in a week',held:'MCX held (within 2%)',rose:'After MCX rose 2%+ in a week'};
 const statusTone:Record<string,string>={late:'bg-destructive/10 text-destructive',due:'bg-amber-500/15 text-amber-700',soon:'bg-sky-500/10 text-sky-700',later:'bg-muted text-muted-foreground'};
 let measure=$derived(dd?.measure==='weight'?'weight':'fine');
</script>

{#snippet head(Icon:typeof Repeat,title:string,note:string)}<div class="flex items-start gap-2.5 border-b px-4 py-3"><Icon class="mt-0.5 size-4 shrink-0"/><div class="min-w-0"><h2 class="font-semibold">{title}</h2><p class="label">{note}</p></div></div>{/snippet}
{#snippet tile(label:string,value:string,sub:string)}<div class="min-w-0 rounded-lg border p-4"><div class="label">{label}</div><div {@attach fit} class="mt-1 text-2xl font-semibold tabular-nums">{value}</div><div class="label mt-1">{sub}</div></div>{/snippet}
{#snippet more(k:string,total:number)}{#if total>few}<Button variant="ghost" class="label h-auto w-full rounded-none border-t px-4 py-2 font-normal" onclick={()=>all[k]=!all[k]}>{all[k]?'Show fewer':`Show all ${total}`}</Button>{/if}{/snippet}

<div class="grid gap-4">
 {#if loading&&!dd}<p class="label px-1">Reading the Deep Dive…</p>{/if}
 {#if failed}<p class="rounded-md border border-destructive/40 px-3 py-2 text-sm text-destructive">{failed}</p>{/if}
 {#if dd}
  <p class="label px-1">Worked out {new Date(dd.at).toLocaleString('en-IN',{dateStyle:'medium',timeStyle:'short'})} from your {dd.metal} bills; weights below are {measure}. It is worked out again each half day in the background.</p>

  <!-- Repeat orders -->
  <section class="min-w-0 rounded-lg border">
   {@render head(Repeat,'Repeat orders','Customers who come back for the same product at the same touch, and when each is due next.')}
   <div class="grid gap-4 p-4 sm:grid-cols-2 lg:grid-cols-4">
    {@render tile('Customers who bought',dd.repeats.parties.toLocaleString('en-IN'),'Of this metal, by product and touch')}
    {@render tile('Came back for the same',dd.repeats.repeatParties.toLocaleString('en-IN'),dd.repeats.parties?`${Math.round(dd.repeats.repeatParties/dd.repeats.parties*100)}% of them`:'None yet')}
    {@render tile('Usual gap',dd.repeats.gapDays?`${dd.repeats.gapDays} days`:'—','Median days between two orders')}
    {@render tile('Gap after a price fall',dd.repeats.fallingGapX?x(dd.repeats.fallingGapX):'—',dd.repeats.fallingGapX?`${dd.repeats.fallingGapX<1?'Sooner':'Later'} than usual after MCX fell 2%+; after a rise ${dd.repeats.risingGapX?x(dd.repeats.risingGapX):'not seen'}`:'Not seen enough yet')}
   </div>
   <div class="overflow-x-auto border-t px-2">
    <Table.Root class="data-table w-full"><thead><tr><th>Customer</th><th>Product</th><th class="num">Touch</th><th class="num">Orders</th><th class="num">Usual weight</th><th class="num">Usual gap</th><th>Next due</th></tr></thead><tbody>
     {#each cap('rep',dd.repeats.lines) as l (l.href+l.party+l.productId+l.touchBps)}<tr>
      <td translate="no">{#if l.href}<a class="font-medium hover:underline" href={l.href}>{l.party}</a>{:else}{l.party}{/if}</td>
      <td translate="no"><a class="hover:underline" href={`/products/${l.productId}`}>{l.product||'Product'}</a></td>
      <td class="num">{l.touchBps?percent(l.touchBps):'—'}</td><td class="num">{l.orders}</td><td class="num">{grams(l.usualMg)}</td>
      <td class="num">{l.gapDays} d<div class="label">{Math.round(l.steadyBps/100)}% steady</div></td>
      <td><span class={['rounded px-1.5 py-0.5 text-xs font-medium',statusTone[l.status]]}>{l.dueIn<0?`${-l.dueIn} days late`:l.dueIn===0?'Today':`in ${l.dueIn} days`}</span><div class="label">{dateLabel(l.next)}</div></td>
     </tr>{:else}<tr><td colspan="7" class="label">No customer has bought the same product at the same touch twice yet.</td></tr>{/each}
    </tbody></Table.Root>
   </div>
   {@render more('rep',dd.repeats.lines.length)}
   {#if dd.repeats.touches.length}<div class="overflow-x-auto border-t px-2">
    <Table.Root class="data-table w-full"><thead><tr><th>Touch</th><th class="num">Customers</th><th class="num">Came back</th><th class="num">Usual gap</th><th class="num">Weight sold</th></tr></thead><tbody>
     {#each dd.repeats.touches as t (t.touchBps)}<tr><td class="tabular-nums">{t.touchBps?percent(t.touchBps):'—'}</td><td class="num">{t.parties}</td><td class="num">{t.repeatParties} <span class="label">({t.parties?Math.round(t.repeatParties/t.parties*100):0}%)</span></td><td class="num">{t.gapDays?`${t.gapDays} d`:'—'}</td><td class="num">{grams(t.weightMg)}</td></tr>{/each}
    </tbody></Table.Root>
   </div>{/if}
  </section>

  <!-- MCX price and demand -->
  <section class="min-w-0 rounded-lg border">
   {@render head(Activity,'MCX price and your demand',`How your sales move with ${dd.price.sym||'MCX'} prices: buying when it falls, holding back when it rises.`)}
   {#if !dd.price.ready}<p class="label p-4">{dd.price.note}</p>{/if}
   {#if dd.price.buckets.length}
    <div class="grid gap-4 p-4 sm:grid-cols-2 lg:grid-cols-4">
     {#each dd.price.buckets as b (b.name)}{@render tile(bucketName[b.name]??b.name,x(b.ratio),`${w(b.perDayMg)} a day · ${b.days} days`)}{/each}
     {@render tile('Elasticity',dd.price.weeks>=12?`${dd.price.elasticity.toFixed(2)}`:'—',dd.price.weeks>=12?`Weekly sales ${dd.price.elasticity<0?'fall':'rise'} ${Math.abs(dd.price.elasticity).toFixed(2)}% for 1% higher price · ${dd.price.weeks} weeks, r ${dd.price.corr.toFixed(2)}`:'Needs 12 weeks')}
     {@render tile('Buying on dips',dd.price.dipX?x(dd.price.dipX):'—',dd.price.dips?`5 days after ${dd.price.dips} one-day falls of 1.5%+`:'No sharp fall seen yet')}
     {@render tile('This week',dd.price.nowBucket?pct(dd.price.nowChangeBps/10000):'—',dd.price.nowBucket?`MCX over 7 days; such weeks sold ${x(dd.price.nowRatio)} the usual`:'No MCX close this week')}
     {#if dd.price.lastClosePaise}{@render tile('Last MCX close',money(dd.price.lastClosePaise),`${dd.price.sym} a kg · ${dateLabel(dd.price.lastDay)}`)}{/if}
    </div>
   {/if}
   {#if dd.price.products.length}<div class="overflow-x-auto border-t px-2">
    <Table.Root class="data-table w-full"><thead><tr><th>Product (sells most)</th><th class="num">After a fall</th><th class="num">After a rise</th><th class="num">Sold ({measure})</th></tr></thead><tbody>
     {#each dd.price.products as p (p.productId)}<tr><td translate="no"><a class="hover:underline" href={`/products/${p.productId}`}>{p.product||'Product'}</a></td><td class={['num',p.fallingX>1.1&&'font-medium text-emerald-700']}>{x(p.fallingX)}</td><td class={['num',p.risingX<0.9&&'text-destructive']}>{x(p.risingX)}</td><td class="num">{grams(p.weightMg)}</td></tr>{/each}
    </tbody></Table.Root>
   </div>{/if}
  </section>

  <div class="grid gap-4 lg:grid-cols-2">
   <!-- Festivals -->
   <section class="min-w-0 rounded-lg border">
    {@render head(CalendarHeart,'Festivals ahead','Each festival\'s past lift in your sales (its days against the 4 weeks before) and what it may bring.')}
    <ul>{#each dd.festivals as f (f.id)}<li class="flex items-start justify-between gap-3 border-b px-4 py-2.5 last:border-0">
     <div class="min-w-0"><div class="font-medium">{f.name}</div><div class="label">{dateLabel(f.next)} · {f.daysAway<=0?'on now':`in ${f.daysAway} days`}{f.years.length?` · seen ${f.years.join(', ')}`:''}</div></div>
     <div class="text-right tabular-nums"><div class={f.uplift>1.05?'font-medium text-emerald-700':''}>{f.uplift?x(f.uplift):'Not seen yet'}</div><div class="label">about {w(f.expectMg)}</div></div>
    </li>{:else}<li class="label px-4 py-3">No festival in the next year on the calendar.</li>{/each}</ul>
   </section>

   <!-- Trending categories -->
   <section class="min-w-0 rounded-lg border">
    {@render head(TrendingUp,'Trending categories','Categories whose last 14 days sold well above an ordinary 14 days of the 12 weeks before; the product list marks them.')}
    <ul>{#each dd.trending as t (t.category)}<li class="flex items-center justify-between gap-3 border-b px-4 py-2.5 last:border-0"><span class="inline-flex items-center gap-1.5 font-medium" translate="no"><TrendingUp class="size-3.5 text-emerald-600"/>{t.category}</span><span class="label tabular-nums">{x(t.ratio)} usual · {w(t.lastMg)} · {t.bills} bills</span></li>
    {:else}<li class="label px-4 py-3">No category is selling well above its usual now.</li>{/each}</ul>
   </section>
  </div>

  <!-- News -->
  {#if dd.news}
   <section class="min-w-0 rounded-lg border">
    {@render head(Newspaper,'News and the price',`The last 3 days of news (bullion, markets, business, politics; India and world), each headline scored by what its words have meant for the next day's ${dd.news.sym} move.`)}
    <div class="grid gap-4 p-4 sm:grid-cols-3">
     {@render tile('News points to',dd.news.mood==='up'?'Higher price':dd.news.mood==='down'?'Lower price':'No clear way',`Score ${dd.news.score>=0?'+':''}${dd.news.score.toFixed(3)}% beyond the usual daily move`)}
     {@render tile('Hit rate',dd.news.checked?`${Math.round(dd.news.hitRate*100)}%`:'—',dd.news.checked?`Right on ${dd.news.checked} of the last news days checked`:'Learns as news days pass')}
     {@render tile('Learned from',`${dd.news.days} days`,dd.news.at?`Weights of ${new Date(dd.news.at).toLocaleDateString('en-IN',{dateStyle:'medium'})}`:'Not worked out yet')}
    </div>
    <p class="border-t px-4 py-3 text-sm">{dd.news.demand}</p>
    <ul class="border-t">{#each cap('news',dd.news.items) as n (n.link)}<li class="flex items-start justify-between gap-3 border-b px-4 py-2.5 last:border-0">
     <div class="min-w-0"><a class="hover:underline" href={n.link} target="_blank" rel="noopener noreferrer">{n.title}</a><div class="label">{n.src} · {n.region==='india'?'India':'World'} · {n.topic} · {dateLabel(n.day)}</div></div>
     <span class={['inline-flex shrink-0 items-center gap-1 text-xs tabular-nums',n.mood==='up'?'text-emerald-700':n.mood==='down'?'text-destructive':'text-muted-foreground']}>{#if n.mood==='up'}<TrendingUp class="size-3.5"/>{:else if n.mood==='down'}<TrendingDown class="size-3.5"/>{/if}{n.score>=0?'+':''}{n.score.toFixed(2)}%</span>
    </li>{:else}<li class="label px-4 py-3">No news read in the last 3 days yet.</li>{/each}</ul>
    {@render more('news',dd.news.items.length)}
    {#if dd.news.upWords.length||dd.news.downWords.length}<div class="grid gap-3 border-t p-4 sm:grid-cols-2">
     <div><div class="label mb-1">Words before a rise</div><div class="flex flex-wrap gap-1">{#each dd.news.upWords as k (k.word)}<Badge variant="outline" class="text-emerald-700" title={`${k.seen} news days`}>{k.word} +{k.weight.toFixed(2)}</Badge>{/each}</div></div>
     <div><div class="label mb-1">Words before a fall</div><div class="flex flex-wrap gap-1">{#each dd.news.downWords as k (k.word)}<Badge variant="outline" class="text-destructive" title={`${k.seen} news days`}>{k.word} {k.weight.toFixed(2)}</Badge>{/each}</div></div>
    </div>{/if}
   </section>
  {/if}
 {/if}
</div>
