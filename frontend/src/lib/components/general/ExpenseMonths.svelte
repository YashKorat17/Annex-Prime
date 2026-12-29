<script lang="ts" module>
 // One month of Expenses & Incomes as the server adds it up (pages.rs expense_months): over every entry, whatever the list
 // below is searched or filtered for.
 export type FlowMonth={month:string;inPaise:number;outPaise:number;count:number;cats:{name:string;inPaise:number;outPaise:number;count:number}[]};
 // The financial year a month is in, by the year it starts in: April to March.
 export const yearOf=(month:string)=>{const [y,m]=month.split('-').map(Number);return m>=4?y:y-1};
 // The dates the list shows: the month picked, or the whole financial year.
 export const flowRange=(year:number,month:string)=>{
  if(!month)return {from:`${year}-04-01`,to:`${year+1}-03-31`};
  const [y,m]=month.split('-').map(Number);
  return {from:`${month}-01`,to:`${month}-${new Date(Date.UTC(y,m,0)).getUTCDate()}`};
 };
 const longMonth=new Intl.DateTimeFormat('en-IN',{month:'long',year:'numeric',timeZone:'UTC'}),shortMonth=new Intl.DateTimeFormat('en-IN',{month:'short',timeZone:'UTC'});
 const at=(month:string)=>new Date(`${month}-15T00:00:00Z`);
 export const monthName=(month:string)=>longMonth.format(at(month));
 export const yearName=(year:number)=>`${year}-${String((year+1)%100).padStart(2,'0')}`;
</script>
<script lang="ts">
 import { fit } from '$lib/fit';
 import { money, today } from '$lib/types';
 import { Button } from '$lib/components/ui/button';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import * as Table from '$lib/components/ui/table';
 import { ChartColumn, ChevronLeft, ChevronRight, Table2, TrendingDown, TrendingUp } from '@lucide/svelte';
 // Expenses & Incomes month by month (v1.94): a financial year's twelve months as bars or a table, the month picked (or the
 // whole year) in figures against the one before it, and what its money went on by category. The list under it shows the
 // entries of what is picked here. listed: the totals of that list, shown instead while it is searched or filtered.
 let {months,year=$bindable(),month=$bindable(),narrowed,listed,picked}:{months:FlowMonth[];year:number;month:string;narrowed:string;listed:{in:number;out:number};picked:()=>void}=$props();
 const none={inPaise:0,outPaise:0,count:0,cats:[] as FlowMonth['cats']};
 let byMonth=$derived(new Map(months.map(m=>[m.month,m])));
 const monthsOf=(y:number)=>Array.from({length:12},(_,i)=>{const m=(i+3)%12+1;return `${i<9?y:y+1}-${String(m).padStart(2,'0')}`});
 let rows=$derived(monthsOf(year).map(m=>({...none,...byMonth.get(m),month:m,label:shortMonth.format(at(m))})));
 // A year's months in one: its money, entries, and each category over the year.
 const sum=(list:typeof none[])=>{
  const cats=new Map<string,FlowMonth['cats'][number]>();
  for(const m of list)for(const c of m.cats){const k=c.name.toLowerCase(),t=cats.get(k)??{name:c.name,inPaise:0,outPaise:0,count:0};t.inPaise+=c.inPaise;t.outPaise+=c.outPaise;t.count+=c.count;cats.set(k,t)}
  return {inPaise:list.reduce((n,m)=>n+m.inPaise,0),outPaise:list.reduce((n,m)=>n+m.outPaise,0),count:list.reduce((n,m)=>n+m.count,0),cats:[...cats.values()]};
 };
 let whole=$derived(sum(rows));
 let shown=$derived(month?rows.find(r=>r.month===month)??none:whole);
 let name=$derived(month?monthName(month):`Year ${yearName(year)}`);
 // The month before the one picked (or the year before), for "12% more than November".
 let before=$derived.by(()=>{
  if(!month)return {name:yearName(year-1),...sum(monthsOf(year-1).map(m=>byMonth.get(m)??none))};
  const [y,m]=month.split('-').map(Number),prev=m===1?`${y-1}-12`:`${y}-${String(m-1).padStart(2,'0')}`;
  return {name:shortMonth.format(at(prev)),...none,...byMonth.get(prev)};
 });
 const against=(now:number,was:number)=>{if(!was)return '';const p=Math.round((now-was)/was*100);return p?`${Math.abs(p).toLocaleString('en-IN')}% ${p>0?'more':'less'} than ${before.name}`:`Same as ${before.name}`};
 let thisMonth=today().slice(0,7);
 let firstYear=$derived(Math.min(yearOf(thisMonth),...months.filter(m=>/^20\d\d-/.test(m.month)).map(m=>yearOf(m.month))));
 let lastYear=$derived(Math.max(yearOf(thisMonth),...months.filter(m=>/^20\d\d-/.test(m.month)).map(m=>yearOf(m.month))));
 function turn(by:number){year+=by;month='';picked()}
 function pick(m:string){month=month===m?'':m;picked()}
 // Both sides of the bars share one scale, so an income and an expense of the same size stand equally tall.
 let top=$derived(Math.max(1,...rows.map(r=>r.inPaise)));let bottom=$derived(Math.max(1,...rows.map(r=>r.outPaise)));
 let upShare=$derived(Math.min(80,Math.max(20,top/(top+bottom)*100)));
 let scale=$derived(Math.max(top/upShare,bottom/(100-upShare)));
 const tall=(paise:number,share:number)=>paise>0?`max(3px,${(paise/scale/share*100).toFixed(2)}%)`:'0';
 let view=$state<'chart'|'table'>('chart');
 let over=$state('');let read=$derived(rows.find(r=>r.month===over));
 // The categories of what is shown, the money out or in, biggest first.
 let side=$state<'out'|'in'>('out');
 const flow=(c:{inPaise:number;outPaise:number})=>side==='in'?c.inPaise:c.outPaise;
 let cats=$derived(shown.cats.filter(c=>flow(c)>0).sort((a,b)=>flow(b)-flow(a)));
 let catTop=$derived(cats.length?flow(cats[0]):1);let catSum=$derived(flow(shown));
 let more=$state(false);
</script>

{#snippet tile(label:string,sign:string,paise:number,note:string,up:boolean,loss=false)}<div class="min-w-0 rounded-2xl border bg-white p-3">
 <div class="label">{label}</div>
 <div {@attach fit} class={['text-lg font-semibold tabular-nums sm:text-xl',loss&&'text-red-700']}>{sign}{money(paise)}</div>
 {#if note}<div class="label flex items-center gap-1 text-xs">{#if up}<TrendingUp class="size-3 shrink-0"/>{:else}<TrendingDown class="size-3 shrink-0"/>{/if}<span class="truncate">{note}</span></div>{/if}
</div>{/snippet}

<section class="mt-3 grid gap-3" aria-label="Expenses and incomes by month">
 <div class="flex flex-wrap items-center justify-between gap-2">
  <div class="no-print flex items-center gap-1">
   <Button size="icon-sm" variant="outline" aria-label="Year before" disabled={year<=firstYear} onclick={()=>turn(-1)}><ChevronLeft/></Button>
   <span class="min-w-28 text-center text-sm font-medium tabular-nums">Apr {year} – Mar {String((year+1)%100).padStart(2,'0')}</span>
   <Button size="icon-sm" variant="outline" aria-label="Year after" disabled={year>=lastYear} onclick={()=>turn(1)}><ChevronRight/></Button>
  </div>
  <div class="no-print flex items-center gap-2">
   {#if month!==thisMonth}<Button size="sm" variant="ghost" onclick={()=>{year=yearOf(thisMonth);month=thisMonth;picked()}}>This month</Button>{/if}
   {#if month}<Button size="sm" variant="ghost" onclick={()=>pick(month)}>Whole year</Button>{/if}
  </div>
 </div>
 <div>
  <h2 class="mb-1.5 text-sm font-medium">{narrowed||name}{#if !narrowed}<span class="label font-normal"> · {shown.count.toLocaleString('en-IN')} entr{shown.count===1?'y':'ies'}</span>{/if}</h2>
  <div class="grid grid-cols-3 gap-2">
   {#if narrowed}
    {@render tile('Incomes','+',listed.in,'',true)}{@render tile('Expenses','−',listed.out,'',true)}{@render tile('Net','',listed.in-listed.out,'',true,listed.in<listed.out)}
   {:else}
    {@render tile('Incomes','+',shown.inPaise,against(shown.inPaise,before.inPaise),shown.inPaise>=before.inPaise)}
    {@render tile('Expenses','−',shown.outPaise,against(shown.outPaise,before.outPaise),shown.outPaise>=before.outPaise)}
    {@render tile('Net','',shown.inPaise-shown.outPaise,'',true,shown.inPaise<shown.outPaise)}
   {/if}
  </div>
 </div>
 <div class="grid gap-3 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
  <div class="min-w-0 rounded-2xl border bg-white p-3 sm:p-4">
   <div class="mb-3 flex flex-wrap items-center justify-between gap-2">
    <div class="flex items-center gap-3 text-sm"><span class="font-medium">Month by month</span>
     <span class="label flex items-center gap-1.5 text-xs"><i class="size-2.5 rounded-sm bg-emerald-600"></i>Incomes</span><span class="label flex items-center gap-1.5 text-xs"><i class="size-2.5 rounded-sm bg-red-600"></i>Expenses</span></div>
    <ToggleGroup.Root type="single" variant="outline" size="sm" class="no-print" value={view} onValueChange={v=>{if(v)view=v as typeof view}} aria-label="Show months as"><ToggleGroup.Item value="chart" aria-label="Bars"><ChartColumn/></ToggleGroup.Item><ToggleGroup.Item value="table" aria-label="Table"><Table2/></ToggleGroup.Item></ToggleGroup.Root>
   </div>
   {#if view==='chart'}
    <!-- Incomes stand above the line and expenses hang below it, so the side tells them apart as well as the color. -->
    <div class="grid grid-cols-12 gap-0.5 sm:gap-1" role="group" aria-label={`Incomes and expenses of ${yearName(year)}, a bar a month; pick one to list its entries`} onpointerleave={()=>over=''}>
     {#each rows as r (r.month)}<button type="button" class={['group grid min-w-0 cursor-pointer rounded-md px-0.5 pt-1 outline-none hover:bg-muted/60 focus-visible:ring-2 focus-visible:ring-ring',month===r.month&&'bg-muted']} aria-pressed={month===r.month} aria-label={`${monthName(r.month)}: incomes ${money(r.inPaise)}, expenses ${money(r.outPaise)}`} onclick={()=>pick(r.month)} onpointerenter={()=>over=r.month} onfocus={()=>over=r.month} onblur={()=>over=''}>
      <span class="grid h-40 w-full justify-items-center sm:h-48" style:grid-template-rows={`${upShare}% ${100-upShare}%`}>
       <span class="flex w-full items-end justify-center border-b border-foreground/30 pb-px"><i class="w-full max-w-5 rounded-t bg-emerald-600" style:height={tall(r.inPaise,upShare)}></i></span>
       <span class="flex w-full items-start justify-center pt-px"><i class="w-full max-w-5 rounded-b bg-red-600" style:height={tall(r.outPaise,100-upShare)}></i></span>
      </span>
      <span class={['truncate py-1 text-center text-[10px] sm:text-xs',month===r.month?'font-semibold':'text-muted-foreground']}>{r.label}</span>
     </button>{/each}
    </div>
    <p class="mt-2 min-h-5 text-xs tabular-nums" aria-live="polite">{#if read}<strong class="font-medium">{monthName(read.month)}</strong>: incomes {money(read.inPaise)} · expenses {money(read.outPaise)} · net {money(read.inPaise-read.outPaise)}{:else}<span class="label">Pick a month to see its entries; pick it again for the whole year.</span>{/if}</p>
   {:else}
    <div class="overflow-x-auto"><Table.Root class="data-table w-full text-sm"><thead><tr><th>Month</th><th class="num">Incomes</th><th class="num">Expenses</th><th class="num">Net</th><th class="num max-sm:hidden">Entries</th></tr></thead><tbody>
     {#each rows as r (r.month)}<tr class={month===r.month?'bg-muted':''}><td class="whitespace-nowrap"><button type="button" class="w-full text-left underline-offset-2 hover:underline" aria-pressed={month===r.month} onclick={()=>pick(r.month)}>{r.label} {r.month.slice(0,4)}</button></td>{#if r.count}<td class="num">{money(r.inPaise)}</td><td class="num">{money(r.outPaise)}</td><td class={['num',r.inPaise<r.outPaise&&'text-red-700']}>{money(r.inPaise-r.outPaise)}</td><td class="num max-sm:hidden">{r.count.toLocaleString('en-IN')}</td>{:else}<td class="num label">—</td><td class="num label">—</td><td class="num label">—</td><td class="num label max-sm:hidden">—</td>{/if}</tr>{/each}
    </tbody><tfoot><tr class="border-t font-semibold"><td>Total</td><td class="num">{money(whole.inPaise)}</td><td class="num">{money(whole.outPaise)}</td><td class={['num',whole.inPaise<whole.outPaise&&'text-red-700']}>{money(whole.inPaise-whole.outPaise)}</td><td class="num max-sm:hidden">{whole.count.toLocaleString('en-IN')}</td></tr></tfoot></Table.Root></div>
   {/if}
  </div>
  <div class="min-w-0 rounded-2xl border bg-white p-3 sm:p-4">
   <div class="mb-3 flex flex-wrap items-center justify-between gap-2"><span class="text-sm font-medium">By category <span class="label font-normal">· {name}</span></span>
    <ToggleGroup.Root type="single" variant="outline" size="sm" class="no-print" value={side} onValueChange={v=>{if(v)side=v as typeof side}} aria-label="Categories of"><ToggleGroup.Item value="out">Expenses</ToggleGroup.Item><ToggleGroup.Item value="in">Incomes</ToggleGroup.Item></ToggleGroup.Root></div>
   {#if cats.length}<ul class="grid gap-2.5">{#each more?cats:cats.slice(0,7) as c (c.name.toLowerCase())}<li class="grid gap-1 text-sm">
     <div class="flex items-baseline justify-between gap-2"><span class="truncate">{c.name||'No category'}</span><span class="shrink-0 tabular-nums">{money(flow(c))} <span class="label text-xs">{Math.round(flow(c)/catSum*100)}%</span></span></div>
     <div class="h-1.5 rounded-full bg-muted"><i class={['block h-full rounded-full',side==='in'?'bg-emerald-600':'bg-red-600']} style:width={`${Math.max(1,flow(c)/catTop*100)}%`}></i></div>
    </li>{/each}</ul>
    {#if cats.length>7}<Button size="sm" variant="ghost" class="no-print mt-2" onclick={()=>more=!more}>{more?'Show fewer':`Show all ${cats.length}`}</Button>{/if}
   {:else}<p class="label py-8 text-center text-sm">No {side==='in'?'incomes':'expenses'} in {name}.</p>{/if}
  </div>
 </div>
</section>
