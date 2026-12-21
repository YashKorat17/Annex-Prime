<script lang="ts">
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { untrack } from 'svelte';
 import { AlertTriangle, BrainCircuit, CalendarRange, Check, CircleCheck, Clock, Coins, FileDown, Hammer, PackageX, Percent, Save, SlidersHorizontal, Sparkles, TrendingDown, TrendingUp, Trophy, Users, Warehouse } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import PriorityBadge from './PriorityBadge.svelte';
 import type {
  Insights,
  MissingProductRow,
  PatternItem,
  StatisticsSummaryReport,
  SummaryRankingRow,
} from '$lib/ai';
 import {
  canWrite,
  dateLabel,
  grams,
  isImitation,
  metalSetting,
  money,
  settingsOf,
  today,
  type BulkEdit,
  type MetalSetting,
 } from '$lib/types';
 import { loadStatisticsSummary } from '$lib/ai';
 import type { WorkspaceStore } from '$lib/workspace.svelte';

 // allModels: root, or someone root lets use every model of AI insights; without it no forecast is drawn (Statistics alone).
 let { store, ai, onRefresh, allModels = true }: { store: WorkspaceStore; ai: Insights | null; onRefresh: (fresh?: boolean) => void | Promise<void>; allModels?: boolean } = $props();

 type Measure = 'amount' | 'weight' | 'fine';
 type ProfitKind = 'amount' | 'fine';
 type PeriodKey = '1m' | '2m' | '6m' | '12m' | 'all' | 'custom';
 type Row = SummaryRankingRow;

 const periods: readonly [PeriodKey, string][] = [['1m', '1 month'], ['2m', '2 months'], ['6m', '6 months'], ['12m', '12 months'], ['all', 'All time'], ['custom', 'Custom']];

 const shiftMonths = (date: string, n: number) => {
  const [y, m, d] = date.split('-').map(Number);
  const t = new Date(Date.UTC(y, m - 1 - n, 1));
  const last = new Date(Date.UTC(t.getUTCFullYear(), t.getUTCMonth() + 1, 0)).getUTCDate();
  t.setUTCDate(Math.min(d, last));
  return t.toISOString().slice(0, 10);
 };

 const day = today();
 const thisMonth = day.slice(0, 7);

 let period = $state<PeriodKey>('1m');
 let customFrom = $state(shiftMonths(day, 1));
 let customTo = $state(day);
 let measure = $state<Measure>('amount');
 let profitKind = $state<ProfitKind>('amount');
 let hoverSales = $state(-1);
 let hoverProfit = $state(-1);
 let hoverErr = $state(-1);

 const few = 5;
 let all = $state<Record<string, boolean>>({});
 const cap = <T,>(key: string, list: T[]) => (all[key] ? list : list.slice(0, few));

 let records = $derived(store.view);
 let company = $derived(store.company);
 let metal = $derived(store.metal);
 let settings = $derived(settingsOf(company));
 let metalDef = $derived(metalSetting(settings, metal));
 let imit = $derived(isImitation(settings, metal));
 let measureOpts = $derived<readonly [Measure, string][]>(imit ? [['amount', 'Amount'], ['weight', 'Weight']] : [['amount', 'Amount'], ['weight', 'Weight'], ['fine', 'Fine']]);
 let activeMeasure = $derived<Measure>(imit && measure === 'fine' ? 'amount' : measure);
 let activeProfitKind = $derived<ProfitKind>(imit ? 'amount' : profitKind);
 let canEditProducts = $derived(canWrite(store.user?.role ?? '', 'products'));
 let canEditSettings = $derived(['owner', 'admin'].includes(store.user?.role ?? ''));

 let from = $derived(period === 'all' ? '' : period === 'custom' ? customFrom : shiftMonths(day, Number(period.slice(0, -1))));
 let to = $derived(period === 'custom' ? (customTo || day) : day);
 let periodLabel = $derived(period === 'all' ? 'All time' : `${from ? dateLabel(from) : 'Start'} – ${dateLabel(to)}`);

 let summary = $state<StatisticsSummaryReport | null>(null);
 let summarySeq = 0;

 async function fetchSummary(fresh = false) {
  const seq = ++summarySeq;
  try {
   const res = await loadStatisticsSummary({
    metal,
    period,
    from: period === 'custom' ? customFrom : undefined,
    to: period === 'custom' ? customTo : undefined,
    measure: activeMeasure,
    profitKind: activeProfitKind,
    missingScope,
    fresh,
   });
   if (seq === summarySeq) summary = res;
  } catch {
   if (seq === summarySeq && !summary) summary = null;
  }
 }

 let tiles = $derived.by(() => {
  const t = summary?.tiles;
  const sales = t?.salesPaise ?? 0;
  const soldBills = t?.soldBills ?? 0;
  const wt = t?.weightMg ?? 0;
  const pcs = t?.piecesSold ?? 0;
  const fine = t?.fineMg ?? 0;
  const avg = t?.avgBillPaise ?? 0;
  const buyers = t?.buyersCount ?? 0;
  return [
   { label: `${metal} sales`, value: money(sales), sub: `${soldBills} bill${soldBills === 1 ? '' : 's'}, less returns` },
   { label: 'Weight sold', value: grams(wt), sub: 'Net weight, after bags' },
   imit
    ? { label: 'Pieces sold', value: pcs.toLocaleString('en-IN'), sub: 'Less returns' }
    : { label: `Fine ${metal.toLowerCase()} sold`, value: grams(fine), sub: 'With touch and wastage' },
   { label: 'Average bill', value: money(avg), sub: `${buyers} buyers bought` },
  ];
 });

 // ---------- General (metal-wide) default rates & wastages ----------
 let genSaleRate = $state<number | undefined>(undefined);
 let genBuyRate = $state<number | undefined>(undefined);
 let genSaleWstg = $state<number | undefined>(undefined);
 let genBuyWstg = $state<number | undefined>(undefined);
 let genBusy = $state(false);

 $effect(() => {
  const m = metalDef;
  untrack(() => {
   genSaleRate = m.saleRatePaise ? m.saleRatePaise / 100 : undefined;
   genBuyRate = m.purchaseRatePaise ? m.purchaseRatePaise / 100 : undefined;
   genSaleWstg = m.saleWastageBps ? m.saleWastageBps / 100 : undefined;
   genBuyWstg = m.purchaseWastageBps ? m.purchaseWastageBps / 100 : undefined;
  });
 });

 async function saveGeneralDefaults() {
  if (!canEditSettings) return;
  const toPaise = (v?: number) => Math.max(0, Math.round((Number(v) || 0) * 100));
  const toBps = (v?: number) => Math.min(10000, Math.max(0, Math.round((Number(v) || 0) * 100)));
  const activeMetal = metal;
  const nextMetals: MetalSetting[] = settings.metals.map(m =>
   m.name === activeMetal
    ? {
       ...m,
       saleRatePaise: toPaise(genSaleRate),
       purchaseRatePaise: toPaise(genBuyRate),
       saleWastageBps: imit ? 0 : toBps(genSaleWstg),
       purchaseWastageBps: imit ? 0 : toBps(genBuyWstg),
      }
    : m
  );
  genBusy = true;
  try {
   await store.updateSettings({ ...settings, metals: nextMetals });
   store.setMetal(activeMetal);
   toast.success(`General defaults for ${activeMetal} saved`);
   void fetchSummary(true);
   void onRefresh(true);
  } catch (e) {
   toast.error((e as Error).message);
  } finally {
   genBusy = false;
  }
 }

 // ---------- Product-wise missing rates/wastages & inline editor ----------
 type ProdDraft = { saleRate?: number; buyRate?: number; saleWstg?: number; buyWstg?: number };
 let prodDrafts = $state<Record<string, ProdDraft>>({});
 let savingProd = $state<Record<string, boolean>>({});
 let selectedIds = $state<string[]>([]);
 let missingScope = $state<'sold' | 'all'>('sold');
 let bulkSaleRate = $state<number | undefined>(undefined);
 let bulkBuyRate = $state<number | undefined>(undefined);
 let bulkSaleWstg = $state<number | undefined>(undefined);
 let bulkBuyWstg = $state<number | undefined>(undefined);
 let bulkBusy = $state(false);

 function draftFor(item: MissingProductRow): ProdDraft {
  return (
   prodDrafts[item.id] ?? {
    saleRate: item.saleRatePaise ? item.saleRatePaise / 100 : undefined,
    buyRate: item.purchaseRatePaise ? item.purchaseRatePaise / 100 : undefined,
    saleWstg: item.saleWastageBps ? item.saleWastageBps / 100 : undefined,
    buyWstg: item.purchaseWastageBps ? item.purchaseWastageBps / 100 : undefined,
   }
  );
 }
 function patchDraft(item: MissingProductRow, patch: Partial<ProdDraft>) {
  prodDrafts[item.id] = { ...draftFor(item), ...patch };
 }

 async function saveProductDefaults(item: MissingProductRow) {
  if (!canEditProducts) return;
  const d = draftFor(item);
  // A figure the product has of its own wins over Statistics' copy (v1.80), so the copy is cleared, never saved: a
  // saved copy once hid the product's later purchase wastage, and would come back if the product's were cleared.
  const pick = (k: keyof ProdDraft, max = Infinity) => item.own?.includes(k) ? 0 : Math.min(max, Math.max(0, Math.round((Number(d[k]) || 0) * 100)));
  const edit: BulkEdit = {
   ids: [item.id],
   profitSaleRatePaise: pick('saleRate'),
   profitPurchaseRatePaise: pick('buyRate'),
   ...(imit
    ? {}
    : {
       profitSaleWastageBps: pick('saleWstg', 10000),
       profitPurchaseWastageBps: pick('buyWstg', 10000),
      }),
  };
  savingProd[item.id] = true;
  try {
   await store.bulkEdit(edit, 'products');
   delete prodDrafts[item.id];
   toast.success(`Saved ${item.name}: for profit only, the product's own rates stay as they are`);
   void fetchSummary(true);
   void onRefresh(true);
  } catch (e) {
   toast.error((e as Error).message);
  } finally {
   savingProd[item.id] = false;
  }
 }

 async function applyBulkToSelected() {
  if (!canEditProducts || !selectedIds.length) return;
  const edit: BulkEdit = { ids: selectedIds };
  if (bulkSaleRate !== undefined && String(bulkSaleRate) !== '') edit.profitSaleRatePaise = Math.max(0, Math.round(Number(bulkSaleRate) * 100));
  if (bulkBuyRate !== undefined && String(bulkBuyRate) !== '') edit.profitPurchaseRatePaise = Math.max(0, Math.round(Number(bulkBuyRate) * 100));
  if (!imit && bulkSaleWstg !== undefined && String(bulkSaleWstg) !== '') edit.profitSaleWastageBps = Math.min(10000, Math.max(0, Math.round(Number(bulkSaleWstg) * 100)));
  if (!imit && bulkBuyWstg !== undefined && String(bulkBuyWstg) !== '') edit.profitPurchaseWastageBps = Math.min(10000, Math.max(0, Math.round(Number(bulkBuyWstg) * 100)));
  if (Object.keys(edit).length === 1) {
   toast.error('Fill in at least one rate or wastage to apply.');
   return;
  }
  bulkBusy = true;
  try {
   const reply = await store.bulkEdit(edit, 'products');
   for (const id of selectedIds) delete prodDrafts[id];
   selectedIds = [];
   toast.success(reply.message || 'Updated selected products');
   void fetchSummary(true);
   void onRefresh(true);
  } catch (e) {
   toast.error((e as Error).message);
  } finally {
   bulkBusy = false;
  }
 }

 $effect(() => {
  void metal;
  void period;
  void customFrom;
  void customTo;
  void activeMeasure;
  void activeProfitKind;
  void missingScope;
  void ai;
  void store.view;
  void fetchSummary(false);
 });

 // ---------- Profit & summary projections from Rust /api/ai/statistics/summary ----------
 let profits = $derived(summary?.profits ?? []);
 let missingProducts = $derived(summary?.missingProducts ?? []);
 let fallbackLines = $derived(summary?.fallbackLines ?? 0);
 let workProfits = $derived(summary?.workProfits ?? []);

 const sum = <T,>(list: T[], key: (x: T) => number) => list.reduce((t, x) => t + key(x), 0);
 let profitTiles = $derived([
  // Fine is the main value: sales and retail bills alike count (touch + wastage) sold − (touch + wastage) bought.
  ...(imit ? [] : [{ label: `Fine ${metal.toLowerCase()} profit`, value: grams(sum(profits, x => x.fine)), sub: 'Sales and retail bills: (touch + sale wstg) − (stock + purchase wstg)' }]),
  { label: 'Amount profit', value: money(sum(profits, x => x.amount)), sub: 'Sales bills: sale rate − purchase rate' },
  // Retail bills as invoices are: their fine margin, and in rupees the making charged less what buying it cost.
  { label: 'Retail profit', value: imit ? money(sum(profits, x => x.retail)) : `${grams(sum(profits, x => x.retailFine ?? 0))} + ${money(sum(profits, x => x.retail))}`, sub: imit ? 'Retail bills: making less purchase rate' : 'Retail bills: fine (touch + wastage − stock) + making less purchase rate' },
  { label: 'Works profit', value: money(sum(workProfits, x => x.profit)), sub: `${sum(workProfits, x => x.works)} work${sum(workProfits, x => x.works) === 1 ? '' : 's'} on processes` },
  { label: 'In rupees, all', value: money(sum(profits, x => x.amount + x.retail) + sum(workProfits, x => x.profit)), sub: fallbackLines ? `Includes ${fallbackLines} line${fallbackLines === 1 ? '' : 's'} via General defaults` : periodLabel },
 ]);

 // ---------- Charts: Monthly Sales + Monthly Profit + Forecast ----------
 let monthly = $derived.by(() => {
  const aiSalesMonths = new Map((ai?.forecast?.[activeMeasure]?.months ?? []).map(m => [m.month, m]));
  return (summary?.monthlySales ?? []).map(m => {
   const am = aiSalesMonths.get(m.month);
   return {
    month: m.month,
    actual: m.actual,
    forecast: !allModels
     ? undefined
     : am?.forecast !== undefined
      ? Math.round(am.forecast)
      : m.trendForecast !== undefined
       ? Math.max(0, Math.round(m.trendForecast))
       : undefined,
   };
  });
 });

 const nice = (v: number) => {
  const p = 10 ** Math.floor(Math.log10(Math.max(1, v)));
  return [1, 2, 2.5, 5, 10].map(k => k * p).find(k => k >= v) ?? v;
 };
 let next = $derived(monthly[13] ?? { month: thisMonth, actual: undefined, forecast: undefined });
 let topSalesChart = $derived(nice(Math.max(1, ...monthly.map(m => Math.max(m.actual ?? 0, m.forecast ?? 0)))));
 const show = (v: number) => (activeMeasure === 'amount' ? money(v) : grams(v));
 const axis = (v: number) =>
  activeMeasure === 'amount'
   ? new Intl.NumberFormat('en-IN', { style: 'currency', currency: 'INR', notation: 'compact', maximumFractionDigits: 1 }).format(v / 100)
   : `${Math.round(v / 1000).toLocaleString('en-IN')} g`;
 const showProfit = (v: number) => (activeProfitKind === 'amount' ? money(v) : grams(v));
 const axisProfit = (v: number) =>
  activeProfitKind === 'amount'
   ? new Intl.NumberFormat('en-IN', { style: 'currency', currency: 'INR', notation: 'compact', maximumFractionDigits: 1 }).format(v / 100)
   : `${Math.round(v / 1000).toLocaleString('en-IN')} g`;
 const monthName = (ym: string, year = false) =>
  new Intl.DateTimeFormat('en-IN', { month: 'short', ...(year ? { year: 'numeric' } : {}), timeZone: 'UTC' }).format(new Date(ym + '-01T00:00:00Z'));

 // Monthly profit (actual from Rust statistics summary + AI predicted profit from profitForecast, in amount or fine)
 let monthlyProfit = $derived.by(() => {
  const aiSeries = activeProfitKind === 'fine' ? ai?.profitForecast?.fine : ai?.profitForecast?.amount;
  const aiMonths = new Map((aiSeries?.months ?? []).map(m => [m.month, m]));
  return (summary?.monthlyProfit ?? []).map(m => {
   const am = aiMonths.get(m.month);
   return {
    month: m.month,
    actual: m.actual,
    forecast: allModels && am?.forecast !== undefined ? Math.round(am.forecast) : undefined,
   };
  });
 });
 let topProfitChart = $derived(nice(Math.max(1, ...monthlyProfit.map(m => Math.max(0, m.actual ?? 0, m.forecast ?? 0)))));
 let nextProfitMonth = $derived(monthlyProfit[13] ?? { month: thisMonth, actual: undefined, forecast: undefined });

 // ---------- Rankings & Stock health (from Rust statistics summary) ----------
 let topProducts = $derived(summary?.topProducts ?? []);
 let topCustomers = $derived(summary?.topCustomers ?? []);
 let byGroup = $derived(summary?.byGroup ?? []);
 let runningOut = $derived(summary?.runningOut ?? []);
 let slow = $derived(summary?.slow ?? []);
 const lasts = (days: number | null, stock: number) => (stock <= 0 ? 'Out of stock' : days === null || !Number.isFinite(days) ? '—' : days < 1 ? 'Under a day' : `${Math.floor(days)} day${Math.floor(days) === 1 ? '' : 's'}`);
 let low = $derived(summary?.lowStock ?? []);
 let lowRacks = $derived(summary?.lowRacks ?? []);
 async function lowPDF() {
  try {
   const { exportLowStockPDF } = await import('$lib/pdf');
   await exportLowStockPDF(company, records, metal);
  } catch (e) {
   toast.error((e as Error).message);
  }
 }

 // ---------- AI Error Learning & Pattern Charts ----------
 let errPoints = $derived.by(() => {
  const list = ai?.statistics?.errorHistory ?? [];
  if (period === 'all') return list;
  const filtered = list.filter(p => (!from || p.day >= from) && (!to || p.day <= to));
  return filtered.length ? filtered : list;
 });
 const EW = 760;
 const EH = 180;
 let errTop = $derived(Math.max(25, Math.min(100, Math.ceil(Math.max(10, ...errPoints.map(e => e.pctError)) / 10) * 10)));
 const ex = (i: number) => (errPoints.length > 1 ? (i / (errPoints.length - 1)) * EW : EW / 2);
 const ey = (v: number) => EH - (Math.min(errTop, Math.max(0, v)) / errTop) * EH;
 let errPath = $derived(errPoints.map((p, i) => `${ex(i)},${ey(p.pctError)}`).join(' '));

 let recentFiltered = $derived.by(() => {
  const list = ai?.statistics?.recent ?? [];
  if (period === 'all') return list;
  const filtered = list.filter(r => (!from || r.targetDay >= from) && (!to || r.targetDay <= to));
  return filtered.length ? filtered : list;
 });

 const patternTone = (p: PatternItem) =>
  p.impact === 'positive' ? 'border-emerald-200 bg-emerald-50/50 text-emerald-950' : p.impact === 'negative' ? 'border-amber-200 bg-amber-50/50 text-amber-950' : 'bg-muted/30';
 let monthPartMax = $derived(Math.max(1, ...(ai?.patterns?.monthPart ?? [0]), ...(ai?.patterns?.monthProfit ?? [0])));
 const monthPartNames = ['1st – 10th', '11th – 20th', '21st – end'];

 function toggleSelectAllMissing() {
  if (selectedIds.length === missingProducts.length) selectedIds = [];
  else selectedIds = missingProducts.map(x => x.id);
 }
</script>

{#snippet toggle(label: string, options: readonly (readonly [string, string])[], value: string, pick: (v: string) => void)}
 <ToggleGroup.Root type="single" variant="outline" size="sm" {value} onValueChange={v => { if (v) pick(v); }} aria-label={label}>
  {#each options as [v, text] (v)}
   <ToggleGroup.Item value={v}>{text}</ToggleGroup.Item>
  {/each}
 </ToggleGroup.Root>
{/snippet}
{#snippet head(Icon: typeof Users, title: string, note: string)}
 <div class="flex items-start gap-2.5"><Icon class="mt-0.5 size-4 shrink-0" /><div><h2 class="font-semibold">{title}</h2><p class="label">{note}</p></div></div>
{/snippet}
{#snippet more(key: string, total: number)}
 {#if total > few}<Button variant="ghost" class="label h-auto w-full rounded-none border-t px-4 py-2 font-normal hover:text-black" onclick={() => (all[key] = !all[key])}>{all[key] ? 'Show fewer' : `Show all ${total}`}</Button>{/if}
{/snippet}
{#snippet ranking(key: string, list: Row[], empty: string)}
 {@const rows = cap(key, list)}
 {@const max = Math.max(1, ...rows.map(r => r[activeMeasure]))}
 <ol>
  {#each rows as r, i (r.id)}
   <li class="grid grid-cols-[1.25rem_minmax(0,1fr)_auto] items-center gap-x-3 border-b px-4 py-2.5 last:border-0">
    <span class="label tabular-nums">{i + 1}</span>
    <span class="min-w-0">
     {#if r.href}<a href={r.href} class="block truncate font-medium hover:underline">{r.name}</a>{:else}<span class="block truncate font-medium">{r.name}</span>{/if}
     {#if r.sub}<span class="label block truncate">{r.sub}</span>{/if}
     <span class="mt-1.5 block h-1.5 overflow-hidden rounded-full bg-muted"><span class="block h-full rounded-full bg-black" style:width={`${(Math.max(0, r[activeMeasure]) / max) * 100}%`}></span></span>
    </span>
    <span class="text-right">
     <span class="block font-medium tabular-nums">{show(r[activeMeasure])}</span>
     <span class="label block tabular-nums">{activeMeasure === 'amount' ? grams(r.weight) : money(r.amount)} · {r.billCount} bill{r.billCount === 1 ? '' : 's'}</span>
    </span>
   </li>
  {:else}
   <li class="label px-4 py-3">{empty}</li>
  {/each}
 </ol>
 {@render more(key, list.length)}
{/snippet}

<div class="grid gap-6">
 <!-- Date range (1 month, 2 months, 6 months, 12 months, All time, Custom) + Measure -->
 <div class="flex flex-wrap items-center justify-between gap-3 rounded-lg border bg-muted/20 p-3">
  <div class="grid gap-1">
   <div class="flex items-center gap-1.5 text-sm font-medium"><CalendarRange class="size-4" />Date range: {periodLabel}</div>
   <p class="label">{metal} sales, profit{allModels ? ', product breakdowns and prediction history' : ' and product breakdowns'} for this period.</p>
  </div>
  <div class="flex flex-wrap items-center gap-2">
   {@render toggle('Date range', periods, period, v => (period = v as PeriodKey))}
   {@render toggle('Measure', measureOpts, activeMeasure, v => { const m = v as Measure; measure = m; if (m === 'fine') profitKind = 'fine'; else if (m === 'amount') profitKind = 'amount'; })}
  </div>
  {#if period === 'custom'}
   <div class="flex w-full flex-wrap items-end gap-3 border-t pt-3">
    <label class="grid gap-1 text-xs"><span class="label">From</span><Input type="date" bind:value={customFrom} max={to} class="h-8 w-40" /></label>
    <label class="grid gap-1 text-xs"><span class="label">To</span><Input type="date" bind:value={customTo} min={customFrom} max={day} class="h-8 w-40" /></label>
   </div>
  {/if}
 </div>

 <!-- Sales summary tiles -->
 <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
  {#each tiles as t (t.label)}
   <div class="min-w-0 rounded-lg border p-4">
    <div class="label">{t.label}</div>
    <div use:fit class="mt-1 text-2xl font-semibold tabular-nums [overflow-wrap:anywhere]">{t.value}</div>
    <div class="label mt-1">{t.sub}</div>
   </div>
  {/each}
 </div>

 <!-- Profit + General / Product-wise Default Rates & Wastage -->
 <section class="min-w-0 rounded-lg border">
  <div class="flex flex-wrap items-start justify-between gap-3 border-b px-4 py-3">
   {@render head(Coins, `Profit · ${periodLabel}`, `Counts product-wise rate & wastage first, falling back to General ${metal} defaults where a product has none.`)}
  </div>

  <!-- General (Metal-wide) default rate & wastage bar -->
  <div class="border-b bg-muted/25 px-4 py-3">
   <div class="mb-2 flex flex-wrap items-center justify-between gap-2">
    <div class="flex items-center gap-1.5 text-sm font-medium">
     <SlidersHorizontal class="size-4" />
     <span>General default rate &amp; wastage ({metal})</span>
    </div>
    <span class="label">Used when a product has no rate or wastage of its own</span>
   </div>
   <div class="grid items-end gap-3 grid-cols-[repeat(auto-fill,minmax(min(100%,10rem),1fr))]">
    <label class="grid gap-1"><span class="label">General sale rate (₹ / g)</span><Input type="number" min="0" step="0.01" placeholder="0" bind:value={genSaleRate} disabled={!canEditSettings || genBusy} /></label>
    <label class="grid gap-1"><span class="label">General purchase rate (₹ / g)</span><Input type="number" min="0" step="0.01" placeholder="0" bind:value={genBuyRate} disabled={!canEditSettings || genBusy} /></label>
    {#if !imit}
     <label class="grid gap-1"><span class="label">General sale wastage (%)</span><Input type="number" min="0" max="100" step="0.01" placeholder="0" bind:value={genSaleWstg} disabled={!canEditSettings || genBusy} /></label>
     <label class="grid gap-1"><span class="label">General purchase wastage (%)</span><Input type="number" min="0" max="100" step="0.01" placeholder="0" bind:value={genBuyWstg} disabled={!canEditSettings || genBusy} /></label>
    {/if}
    <div class="col-span-full">
     {#if canEditSettings}
      <Button size="sm" disabled={genBusy} onclick={saveGeneralDefaults}><Save data-icon="inline-start" />{genBusy ? 'Saving…' : 'Save general defaults'}</Button>
     {:else}
      <span class="label">Admins can save general defaults</span>
     {/if}
    </div>
   </div>
  </div>

  <!-- Missing wastage / rate products panel with inline product-wise editor -->
  {#if missingProducts.length || missingScope === 'all'}
   <div class="border-b bg-amber-50/40">
    <div class="flex flex-wrap items-center justify-between gap-2 border-b px-4 py-2.5">
     <div class="flex items-center gap-2 text-sm font-medium text-amber-950">
      <AlertTriangle class="size-4 shrink-0 text-amber-700" />
      <span>{missingProducts.length} product{missingProducts.length === 1 ? '' : 's'} missing own {imit ? 'rate' : 'wastage or rate'}</span>
     </div>
     <span class="label w-full">Rates and wastages set here count profit only, where the product has none of its own: the products, and what bills fill in, stay as they are.</span>
     <div class="flex flex-wrap items-center gap-2">
      {@render toggle('Show missing', [['sold', 'Sold in range'], ['all', 'All products']], missingScope, v => (missingScope = v as 'sold' | 'all'))}
     </div>
    </div>

    {#if missingProducts.length}
     {#if canEditProducts}
      <div class="flex flex-wrap items-end gap-2 border-b bg-white/70 px-4 py-2.5">
       <span class="label mr-1 font-medium text-foreground">Bulk set ({selectedIds.length} selected):</span>
       <label class="grid gap-0.5"><span class="label text-[11px]">Sale ₹/g</span><Input class="h-8 w-24" type="number" min="0" step="0.01" placeholder="—" bind:value={bulkSaleRate} /></label>
       <label class="grid gap-0.5"><span class="label text-[11px]">Purchase ₹/g</span><Input class="h-8 w-24" type="number" min="0" step="0.01" placeholder="—" bind:value={bulkBuyRate} /></label>
       {#if !imit}
        <label class="grid gap-0.5"><span class="label text-[11px]">Sale wstg %</span><Input class="h-8 w-20" type="number" min="0" max="100" step="0.01" placeholder="—" bind:value={bulkSaleWstg} /></label>
        <label class="grid gap-0.5"><span class="label text-[11px]">Buy wstg %</span><Input class="h-8 w-20" type="number" min="0" max="100" step="0.01" placeholder="—" bind:value={bulkBuyWstg} /></label>
       {/if}
       <Button size="sm" variant="outline" disabled={!selectedIds.length || bulkBusy} onclick={applyBulkToSelected}>{bulkBusy ? 'Applying…' : 'Apply to selected'}</Button>
      </div>
     {/if}
     <div class="overflow-x-auto bg-white">
      <Table.Root class="data-table w-full">
       <thead>
        <tr>
         {#if canEditProducts}<th class="pl-4"><Checkbox aria-label="Select all missing products" checked={selectedIds.length > 0 && selectedIds.length === missingProducts.length} onCheckedChange={toggleSelectAllMissing} /></th>{/if}
         <th class={canEditProducts ? '' : 'pl-4'}>Product</th>
         <th>Missing</th>
         <th class="num">Sale ₹/g</th>
         <th class="num">Buy ₹/g</th>
         {#if !imit}<th class="num">Sale wstg %</th><th class="num">Buy wstg %</th>{/if}
         <th class="pr-4 text-right">Save</th>
        </tr>
       </thead>
       <tbody>
        {#each cap('missing', missingProducts) as item (item.id)}
         {@const d = draftFor(item)}
         <tr>
          {#if canEditProducts}
           <td class="pl-4"><Checkbox aria-label={`Select ${item.name}`} checked={selectedIds.includes(item.id)} onCheckedChange={v => (selectedIds = v ? [...selectedIds, item.id] : selectedIds.filter(id => id !== item.id))} /></td>
          {/if}
          <td class={canEditProducts ? '' : 'pl-4'}>
           <a href={`/products/${item.id}/edit`} class="font-medium hover:underline">{item.name}</a>
           <div class="label">{item.sub}{item.soldMg ? ` · Sold ${grams(item.soldMg)}` : ''}</div>
          </td>
          <td>
           <div class="flex flex-wrap gap-1">
            {#each item.tags as t (t)}<span class="rounded bg-amber-100 px-1.5 py-0.5 text-[11px] font-medium text-amber-900">{t}</span>{/each}
           </div>
           <div class="label text-[11px]">
            {#if item.uncounted.length}Not counted: {item.uncounted.join(', ')}{:else if item.coveredByGeneral}Using General defaults{/if}
           </div>
          </td>
          <td class="num"><Input class="ml-auto h-8 w-24 text-right" type="number" min="0" step="0.01" disabled={!canEditProducts || item.own?.includes('saleRate')} title={item.own?.includes('saleRate') ? "The product's own figure: change it on the product" : undefined} value={d.saleRate ?? ''} placeholder={metalDef.saleRatePaise ? String(metalDef.saleRatePaise / 100) : '0'} oninput={e => patchDraft(item, { saleRate: e.currentTarget.value === '' ? undefined : Number(e.currentTarget.value) })} /></td>
          <td class="num"><Input class="ml-auto h-8 w-24 text-right" type="number" min="0" step="0.01" disabled={!canEditProducts || item.own?.includes('buyRate')} title={item.own?.includes('buyRate') ? "The product's own figure: change it on the product" : undefined} value={d.buyRate ?? ''} placeholder={metalDef.purchaseRatePaise ? String(metalDef.purchaseRatePaise / 100) : '0'} oninput={e => patchDraft(item, { buyRate: e.currentTarget.value === '' ? undefined : Number(e.currentTarget.value) })} /></td>
          {#if !imit}
           <td class="num"><Input class="ml-auto h-8 w-20 text-right" type="number" min="0" max="100" step="0.01" disabled={!canEditProducts || item.own?.includes('saleWstg')} title={item.own?.includes('saleWstg') ? "The product's own figure: change it on the product" : undefined} value={d.saleWstg ?? ''} placeholder={metalDef.saleWastageBps ? String(metalDef.saleWastageBps / 100) : '0'} oninput={e => patchDraft(item, { saleWstg: e.currentTarget.value === '' ? undefined : Number(e.currentTarget.value) })} /></td>
           <td class="num"><Input class="ml-auto h-8 w-20 text-right" type="number" min="0" max="100" step="0.01" disabled={!canEditProducts || item.own?.includes('buyWstg')} title={item.own?.includes('buyWstg') ? "The product's own figure: change it on the product" : undefined} value={d.buyWstg ?? ''} placeholder={metalDef.purchaseWastageBps ? String(metalDef.purchaseWastageBps / 100) : '0'} oninput={e => patchDraft(item, { buyWstg: e.currentTarget.value === '' ? undefined : Number(e.currentTarget.value) })} /></td>
          {/if}
          <td class="pr-4 text-right">
           {#if canEditProducts}
            <Button size="sm" variant="outline" disabled={savingProd[item.id]} onclick={() => saveProductDefaults(item)}>{savingProd[item.id] ? '…' : 'Save'}</Button>
           {:else}
            <span class="label">Read only</span>
           {/if}
          </td>
         </tr>
        {/each}
       </tbody>
      </Table.Root>
     </div>
     {@render more('missing', missingProducts.length)}
    {:else}
     <p class="label bg-white px-4 py-3">All products in {metal} have their own rates{imit ? '' : ' and wastages'} set.</p>
    {/if}
   </div>
  {/if}

  <!-- Profit KPI tiles -->
  <div class="grid gap-4 p-4 sm:grid-cols-2 lg:grid-cols-5">
   {#each profitTiles as t (t.label)}
    <div class="min-w-0 rounded-lg border p-4">
     <div class="label">{t.label}</div>
     <div class={['mt-1 text-2xl font-semibold tabular-nums [overflow-wrap:anywhere]', t.value.startsWith('-') || t.value.startsWith('−') ? 'text-destructive' : '']}>{t.value}</div>
     <div class="label mt-1">{t.sub}</div>
    </div>
   {/each}
  </div>

  <div class="grid gap-6 border-t p-4 lg:grid-cols-2">
   <div class="min-w-0">
    <h3 class="mb-2 font-medium">By product</h3>
    <div class="overflow-x-auto rounded-md border px-2">
     <Table.Root class="data-table w-full">
      <thead><tr><th>Product</th><th class="num">Net sold</th>{#if !imit}<th class="num">Fine profit</th>{/if}<th class="num">Amount profit</th><th class="num">Retail profit</th></tr></thead>
      <tbody>
       {#each cap('profit', profits) as r (r.id)}
        <tr>
         <td>{#if r.href}<a href={r.href} class="font-medium hover:underline">{r.name}</a>{:else}<span class="font-medium">{r.name}</span>{/if}<div class="label">{r.sub}{r.usedGeneral ? ' · general default' : ''}</div></td>
         <td class="num">{grams(r.net)}</td>
         {#if !imit}<td class="num">{grams(r.fine)}</td>{/if}
         <td class="num">{money(r.amount)}</td>
         <td class="num">{#if !imit && r.retailFine}{grams(r.retailFine)} + {/if}{money(r.retail)}</td>
        </tr>
       {:else}
        <tr><td colspan="5" class="label">No sales of products with {imit ? 'rates' : 'wastages or rates'} in {periodLabel}. Set product-wise or General defaults above.</td></tr>
       {/each}
      </tbody>
     </Table.Root>
    </div>
    {@render more('profit', profits.length)}
   </div>
   <div class="min-w-0">
    <h3 class="mb-2 flex items-center gap-1.5 font-medium"><Hammer class="size-4" />Works, by process</h3>
    <div class="overflow-x-auto rounded-md border px-2">
     <Table.Root class="data-table w-full">
      <thead><tr><th>Process</th><th class="num">Steps</th><th class="num">Works</th><th class="num">Customers pay</th><th class="num">Works cost</th><th class="num">Profit</th></tr></thead>
      <tbody>
       {#each cap('works', workProfits) as r (r.name)}
        <tr><td class="font-medium">{r.name}</td><td class="num">{r.steps}</td><td class="num">{r.works}</td><td class="num">{money(r.earned)}</td><td class="num">{money(r.cost)}</td><td class="num">{money(r.profit)}</td></tr>
       {:else}
        <tr><td colspan="6" class="label">No work on a customer's process in {periodLabel}.</td></tr>
       {/each}
      </tbody>
     </Table.Root>
    </div>
    {@render more('works', workProfits.length)}
   </div>
  </div>
 </section>

 <!-- Profit & Profit Forecast Chart + Sales & Sales Forecast Chart -->
 <div class="grid gap-6 lg:grid-cols-2">
  <section class="min-w-0 rounded-lg border">
   <div class="flex flex-wrap items-start justify-between gap-3 border-b px-4 py-3">
    {@render head(Coins, allModels ? 'Monthly profit and AI forecast' : 'Monthly profit', `Actual ${activeProfitKind === 'fine' ? `fine ${metal.toLowerCase()}` : 'rupee'} profit for the last 12 months${allModels ? ' plus AI-calibrated 3-month profit forecast' : ''}.`)}
    <div class="flex items-center gap-3">
     {#if !imit}{@render toggle('Profit measure', [['amount', 'Amount'], ['fine', 'Fine']], activeProfitKind, v => (profitKind = v as ProfitKind))}{/if}
     {#if nextProfitMonth.forecast !== undefined}<div class="text-right"><div class="label">Expected in {monthName(nextProfitMonth.month, true)}</div><div use:fit class="text-xl font-semibold tabular-nums text-emerald-700">{showProfit(nextProfitMonth.forecast)}</div></div>{/if}
    </div>
   </div>
   <div class="p-4">
    <div class="relative h-56 pl-14">
     {#each [1, 0.5, 0] as f (f)}
      <div class={['absolute right-0 left-14 border-t', f ? 'border-dashed' : 'border-foreground/40']} style:bottom={`${f * 100}%`}>
       <span class="label absolute top-0 -left-14 w-12 -translate-y-1/2 text-right tabular-nums">{axisProfit(topProfitChart * f)}</span>
      </div>
     {/each}
     <div class="absolute inset-y-0 right-0 left-14 flex items-end gap-0.5" role="presentation" onmouseleave={() => (hoverProfit = -1)}>
      {#each monthlyProfit as m, i (m.month)}
       <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
       <div class="relative flex h-full min-w-0 flex-1 items-end justify-center" role="img" aria-label={`${monthName(m.month, true)} profit`} onmouseenter={() => (hoverProfit = i)}>
        {#if hoverProfit === i}<div class="absolute inset-0 rounded-md bg-muted"></div>{/if}
        {#if m.forecast !== undefined}<div class="absolute bottom-0 w-3/5 max-w-8 rounded-t-[4px] border border-b-0 border-dashed border-emerald-700 bg-emerald-500/20" style:height={`${(Math.max(0, m.forecast) / topProfitChart) * 100}%`}></div>{/if}
        {#if (m.actual ?? 0) > 0}<div class="relative w-3/5 max-w-8 rounded-t-[4px] bg-emerald-700" style:height={`${(Math.max(0, m.actual ?? 0) / topProfitChart) * 100}%`}></div>{/if}
       </div>
      {/each}
     </div>
     {#if hoverProfit >= 0}
      {@const m = monthlyProfit[hoverProfit]}
      <div class="pointer-events-none absolute top-0 z-10 grid min-w-44 gap-0.5 rounded-md border bg-white px-3 py-2 text-xs shadow-md" style:left={`calc(3.5rem + (100% - 3.5rem) * ${(hoverProfit + 0.5) / monthlyProfit.length})`} style:transform={`translateX(${hoverProfit < 3 ? '0' : hoverProfit > monthlyProfit.length - 4 ? '-100%' : '-50%'})`}>
       <div class="font-medium">{monthName(m.month, true)}{m.month === thisMonth ? ' · so far' : ''}</div>
       {#if m.actual !== undefined}<div class="flex justify-between gap-4"><span class="text-muted-foreground">Profit</span><span class="tabular-nums">{showProfit(m.actual)}</span></div>{/if}
       {#if m.forecast !== undefined}<div class="flex justify-between gap-4"><span class="text-muted-foreground">AI Forecast</span><span class="tabular-nums text-emerald-700">{showProfit(m.forecast)}</span></div>{/if}
      </div>
     {/if}
    </div>
    <div class="mt-2 flex gap-0.5 pl-14">{#each monthlyProfit as m, i (m.month)}<span class={['label min-w-0 flex-1 truncate text-center', i % 2 && 'max-sm:invisible', m.month === thisMonth && 'font-semibold text-foreground']}>{monthName(m.month)}</span>{/each}</div>
    <div class="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2">
     <span class="label inline-flex items-center gap-1.5"><span class="size-3 rounded-[3px] bg-emerald-700"></span>Actual profit</span>
     {#if allModels}<span class="label inline-flex items-center gap-1.5"><span class="size-3 rounded-[3px] border border-dashed border-emerald-700 bg-emerald-500/20"></span>AI profit forecast</span>{/if}
    </div>
   </div>
  </section>

  <section class="min-w-0 rounded-lg border">
   <div class="flex flex-wrap items-start justify-between gap-3 border-b px-4 py-3">
    {@render head(TrendingUp, allModels ? 'Monthly sales and forecast' : 'Monthly sales', `The last 12 months${allModels ? ', this month so far, and the next 3 months' : ' and this month so far'} (${activeMeasure === 'fine' ? 'fine' : activeMeasure === 'weight' ? 'net weight' : 'amount'}).`)}
    {#if next.forecast !== undefined}<div class="text-right"><div class="label">Expected in {monthName(next.month, true)}</div><div use:fit class="text-xl font-semibold tabular-nums">{show(next.forecast)}</div></div>{/if}
   </div>
   <div class="p-4">
    <div class="relative h-56 pl-14">
     {#each [1, 0.5, 0] as f (f)}<div class={['absolute right-0 left-14 border-t', f ? 'border-dashed' : 'border-foreground/40']} style:bottom={`${f * 100}%`}><span class="label absolute top-0 -left-14 w-12 -translate-y-1/2 text-right tabular-nums">{axis(topSalesChart * f)}</span></div>{/each}
     <div class="absolute inset-y-0 right-0 left-14 flex items-end gap-0.5" role="presentation" onmouseleave={() => (hoverSales = -1)}>
      {#each monthly as m, i (m.month)}
       <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
       <div class="relative flex h-full min-w-0 flex-1 items-end justify-center" role="img" aria-label={`${monthName(m.month, true)} sales`} onmouseenter={() => (hoverSales = i)}>
        {#if hoverSales === i}<div class="absolute inset-0 rounded-md bg-muted"></div>{/if}
        {#if m.forecast !== undefined}<div class="absolute bottom-0 w-3/5 max-w-8 rounded-t-[4px] border border-b-0 border-dashed border-muted-foreground bg-[repeating-linear-gradient(135deg,var(--input)_0_2px,transparent_2px_6px)]" style:height={`${(Math.max(0, m.forecast) / topSalesChart) * 100}%`}></div>{/if}
        {#if m.actual}<div class="relative w-3/5 max-w-8 rounded-t-[4px] bg-black" style:height={`${(Math.max(0, m.actual) / topSalesChart) * 100}%`}></div>{/if}
       </div>
      {/each}
     </div>
     {#if hoverSales >= 0}
      {@const m = monthly[hoverSales]}
      <div class="pointer-events-none absolute top-0 z-10 grid min-w-40 gap-0.5 rounded-md border bg-white px-3 py-2 text-xs shadow-md" style:left={`calc(3.5rem + (100% - 3.5rem) * ${(hoverSales + 0.5) / monthly.length})`} style:transform={`translateX(${hoverSales < 3 ? '0' : hoverSales > monthly.length - 4 ? '-100%' : '-50%'})`}>
       <div class="font-medium">{monthName(m.month, true)}{m.month === thisMonth ? ' · so far' : ''}</div>
       {#if m.actual !== undefined}<div class="flex justify-between gap-4"><span class="text-muted-foreground">Sales</span><span class="tabular-nums">{show(m.actual)}</span></div>{/if}
       {#if m.forecast !== undefined}<div class="flex justify-between gap-4"><span class="text-muted-foreground">Forecast</span><span class="tabular-nums">{show(m.forecast)}</span></div>{/if}
      </div>
     {/if}
    </div>
    <div class="mt-2 flex gap-0.5 pl-14">{#each monthly as m, i (m.month)}<span class={['label min-w-0 flex-1 truncate text-center', i % 2 && 'max-sm:invisible', m.month === thisMonth && 'font-semibold text-foreground']}>{monthName(m.month)}</span>{/each}</div>
    <div class="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2">
     <span class="label inline-flex items-center gap-1.5"><span class="size-3 rounded-[3px] bg-black"></span>Sales</span>
     {#if allModels}<span class="label inline-flex items-center gap-1.5"><span class="size-3 rounded-[3px] border border-dashed border-muted-foreground bg-[repeating-linear-gradient(135deg,var(--input)_0_2px,transparent_2px_6px)]"></span>Forecast</span>{/if}
    </div>
   </div>
  </section>
 </div>

 <!-- AI Self-Correction Loop, Error Trend Chart & Discovered Patterns -->
 {#if allModels && ai?.statistics}
  {@const st = ai.statistics}
  {@const kinds = Object.entries(st.byKind ?? {})}
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(BrainCircuit, `AI prediction database & learning loop (${st.database})`, st.note || 'Every forecast (sales, profit, demand, reorder, customers) is saved permanently, compared against actuals once target windows close, and used to calibrate future predictions.')}</div>
   <div class="grid gap-4 p-4 sm:grid-cols-2 xl:grid-cols-4">
    <div class="min-w-0 rounded-lg border p-4"><div class="label">Stored predictions</div><div use:fit class="mt-1 text-2xl font-semibold tabular-nums [overflow-wrap:anywhere]">{st.totalPredictions}</div><div class="label mt-1">{st.evaluated} checked · {st.pending} upcoming</div></div>
    <div class="min-w-0 rounded-lg border p-4"><div class="label">Achievements</div><div use:fit class="mt-1 text-2xl font-semibold tabular-nums text-emerald-700">{st.achievements}</div><div class="label mt-1">{st.evaluated ? `${st.accuracyPct.toFixed(1)}% hit rate` : 'Pending first evaluation'}</div></div>
    <div class="min-w-0 rounded-lg border p-4"><div class="label">Errors</div><div use:fit class="mt-1 text-2xl font-semibold tabular-nums [overflow-wrap:anywhere]">{st.errors}</div><div class="label mt-1">{st.evaluated ? `Mean error ${st.meanPctError.toFixed(1)}%` : '—'}</div></div>
    <div class="min-w-0 rounded-lg border p-4"><div class="label">Win streak</div><div use:fit class="mt-1 text-2xl font-semibold tabular-nums [overflow-wrap:anywhere]">{st.streak}</div><div class="label mt-1">Consecutive achieved windows</div></div>
   </div>

   {#if errPoints.length > 0}
    <div class="border-t p-4">
     <div class="mb-2 flex flex-wrap items-center justify-between gap-2">
      <div>
       <h3 class="font-medium">Prediction error trend across repeated checks</h3>
       <p class="label">Lower % error means the feedback loop is calibrating closer to your real sales &amp; profit.</p>
      </div>
      {#if ai.patterns?.errorTrend && ai.patterns.errorTrend !== 'pending'}
       <span class={['rounded-full px-2.5 py-0.5 text-xs font-medium', ai.patterns.errorTrend === 'improving' ? 'bg-emerald-100 text-emerald-800' : 'bg-muted text-foreground']}>
        Error trend: {ai.patterns.errorTrend}
       </span>
      {/if}
     </div>
     <div class="relative h-48 pl-12">
      {#each [1, 0.5, 0] as f (f)}
       <div class={['absolute right-0 left-12 border-t', f ? 'border-dashed' : 'border-foreground/40']} style:bottom={`${f * 100}%`}>
        <span class="label absolute top-0 -left-12 w-10 -translate-y-1/2 text-right tabular-nums">{Math.round(errTop * f)}%</span>
       </div>
      {/each}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="absolute inset-y-0 right-0 left-12" onmousemove={e => {
       const box = e.currentTarget.getBoundingClientRect();
       hoverErr = Math.max(0, Math.min(errPoints.length - 1, Math.round(((e.clientX - box.left) / box.width) * (errPoints.length - 1))));
      }} onmouseleave={() => (hoverErr = -1)}>
       <svg viewBox={`0 0 ${EW} ${EH}`} preserveAspectRatio="none" class="size-full overflow-visible" aria-hidden="true">
        <polyline points={errPath} fill="none" class="stroke-black" stroke-width="2" stroke-linejoin="round" vector-effect="non-scaling-stroke" />
        {#each errPoints as pt, i (i)}
         <circle cx={ex(i)} cy={ey(pt.pctError)} r="3.5" class={pt.achieved ? 'fill-emerald-600' : 'fill-red-600'} />
        {/each}
       </svg>
       {#if hoverErr >= 0 && errPoints[hoverErr]}
        {@const pt = errPoints[hoverErr]}
        <div class="pointer-events-none absolute top-0 z-10 grid min-w-44 gap-0.5 rounded-md border bg-white px-3 py-2 text-xs shadow-md" style:left={`${(ex(hoverErr) / EW) * 100}%`} style:transform={`translateX(${hoverErr < 3 ? '0' : hoverErr > errPoints.length - 4 ? '-100%' : '-50%'})`}>
         <div class="font-medium">{pt.targetName}</div>
         <div class="label">{dateLabel(pt.day)} · {pt.kind.replace('_', ' ')}</div>
         <div class="flex justify-between gap-4"><span class="text-muted-foreground">% Error</span><span class="font-medium tabular-nums">{pt.pctError.toFixed(1)}% ({pt.achieved ? 'Achieved' : 'Error'})</span></div>
        </div>
       {/if}
      </div>
     </div>
    </div>
   {/if}

   <div class="grid gap-6 border-t p-4 lg:grid-cols-2">
    <div class="min-w-0">
     <h3 class="mb-2 font-medium">Self-correction calibration by category</h3>
     <div class="overflow-x-auto rounded-md border px-2">
      <Table.Root class="data-table w-full">
       <thead><tr><th>Area</th><th class="num">Stored</th><th class="num">Checked</th><th class="num">Hit rate</th><th class="num">Bias</th></tr></thead>
       <tbody>
        {#each kinds as [k, v] (k)}
         <tr>
          <td class="font-medium capitalize">{k.replace('_', ' ')}</td>
          <td class="num">{v.total}</td>
          <td class="num">{v.evaluated}</td>
          <td class="num">{v.evaluated ? `${v.accuracyPct.toFixed(1)}%` : '—'}</td>
          <td class="num tabular-nums">{v.biasFactor.toFixed(3)}× <span class="label">±{v.rangeScale.toFixed(2)}×</span></td>
         </tr>
        {:else}
         <tr><td colspan="5" class="label">Baseline predictions stored; category breakdowns update automatically.</td></tr>
        {/each}
       </tbody>
      </Table.Root>
     </div>
    </div>

    <div class="min-w-0">
     <h3 class="mb-2 font-medium">Evaluated predictions vs actual outcomes</h3>
     <div class="overflow-x-auto rounded-md border px-2">
      <Table.Root class="data-table w-full">
       <thead><tr><th>Target</th><th>Window</th><th class="num">Predicted</th><th class="num">Actual</th><th class="num">Result</th></tr></thead>
       <tbody>
        {#each cap('recent', recentFiltered) as r (r.id)}
         <tr>
          <td><span class="font-medium">{r.targetName}</span><div class="label capitalize">{r.kind.replace('_', ' ')}</div></td>
          <td class="label">{dateLabel(r.madeDay)} → {dateLabel(r.targetDay)}</td>
          <td class="num tabular-nums">{r.measure === 'amount' ? money(Math.round(r.predicted)) : r.measure === 'weight' || r.measure === 'fine' ? grams(Math.round(r.predicted)) : r.predicted.toFixed(1)}</td>
          <td class="num tabular-nums">{r.measure === 'amount' ? money(Math.round(r.actual ?? 0)) : r.measure === 'weight' || r.measure === 'fine' ? grams(Math.round(r.actual ?? 0)) : (r.actual ?? 0).toFixed(1)}</td>
          <td class="num"><span class={['text-xs font-semibold', r.achieved ? 'text-emerald-700' : 'text-destructive']}>{r.achieved ? 'Achieved' : 'Error'} ({(r.pctError ?? 0).toFixed(1)}%)</span></td>
         </tr>
        {:else}
         <tr><td colspan="5" class="label">No completed prediction window yet. Future runs compare predictions against actual ledger results.</td></tr>
        {/each}
       </tbody>
      </Table.Root>
     </div>
     {@render more('recent', recentFiltered.length)}
    </div>
   </div>
  </section>
 {/if}

 <!-- Patterns found from past data -->
 {#if allModels && ai?.patterns && (ai.patterns.items.length || ai.patterns.monthPart.some(v => v > 0))}
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(Sparkles, 'Patterns discovered from past data', 'Recurring weekday, monthly cycle, seasonal, product rhythm, and prediction-error patterns.')}</div>
   <div class="grid gap-4 p-4 lg:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
    <div class="grid gap-3 sm:grid-cols-2">
     {#each ai.patterns.items as p (p.id)}
      <div class={['rounded-lg border p-3', patternTone(p)]}>
       <div class="flex items-start justify-between gap-2">
        <span class="font-medium">{p.title}</span>
        {#if p.metric}<span class="shrink-0 rounded bg-white/80 px-1.5 py-0.5 text-xs font-semibold tabular-nums">{p.metric}</span>{/if}
       </div>
       <p class="label mt-1">{p.detail}</p>
      </div>
     {/each}
    </div>
    <div class="min-w-0 rounded-lg border p-4">
     <h3 class="font-medium">Within-month sales &amp; profit cycle</h3>
     <p class="label mb-3">Average daily volume across the past year.</p>
     <ol class="grid gap-3">
      {#each monthPartNames as label, idx (label)}
       {@const sv = ai.patterns.monthPart[idx] ?? 0}
       {@const pv = ai.patterns.monthProfit[idx] ?? 0}
       <li class="grid gap-1 text-sm">
        <div class="flex justify-between gap-2"><span class="font-medium">{label}</span><span class="tabular-nums">{money(Math.round(sv))} <span class="label">({money(Math.round(pv))} profit)</span></span></div>
        <span class="block h-2 overflow-hidden rounded-full bg-muted"><span class="block h-full rounded-full bg-black" style:width={`${(Math.max(0, sv) / monthPartMax) * 100}%`}></span></span>
       </li>
      {/each}
     </ol>
    </div>
   </div>
  </section>
 {/if}

 <!-- Top selling products & Top customers -->
 <div class="grid gap-6 lg:grid-cols-2">
  <section class="min-w-0 rounded-lg border"><div class="border-b px-4 py-3">{@render head(Trophy, 'Top selling products', `Best in ${periodLabel} by ${activeMeasure}${activeMeasure === 'amount' ? ', before tax' : ''}.`)}</div>{@render ranking('products', topProducts, 'No sales in this period.')}</section>
  <section class="min-w-0 rounded-lg border"><div class="border-b px-4 py-3">{@render head(Users, 'Top customers', `Biggest buyers in ${periodLabel} by ${activeMeasure}.`)}</div>{@render ranking('customers', topCustomers, 'No sales in this period.')}</section>
 </div>

 <!-- Stock running out & Not selling -->
 <div class="grid gap-6 lg:grid-cols-2">
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(Clock, 'Stock running out', 'At the pace of the last 90 days of sales. To order covers the next 30 days.')}</div>
   <div class="overflow-x-auto">
    <Table.Root class="data-table w-full">
     <thead><tr><th class="pl-4">Product</th><th class="num">Sells a day</th><th class="num">Stock</th><th class="num">Lasts</th><th class="num pr-4">To order</th></tr></thead>
     <tbody>
      {#each cap('running', runningOut) as x (x.id)}
       <tr>
        <td class="pl-4"><a href={x.href} class="font-medium hover:underline">{x.name}</a><div class="label">{x.sub}</div></td>
        <td class="num">{grams(Math.round(x.perDay))}</td>
        <td class="num">{grams(x.stock)}</td>
        <td class={['num', (x.days ?? Infinity) < 15 && 'font-semibold']}>{lasts(x.days, x.stock)}</td>
        <td class="num pr-4">{x.need ? grams(x.need) : '—'}</td>
       </tr>
      {:else}
       <tr><td colspan="5" class="label pl-4">No product sold in the last 90 days.</td></tr>
      {/each}
     </tbody>
    </Table.Root>
   </div>
   {@render more('running', runningOut.length)}
  </section>
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(PackageX, 'Not selling', 'In stock, but no sales in the last 90 days. Heaviest first.')}</div>
   <ul>
    {#each cap('slow', slow) as x (x.id)}
     <li class="border-b last:border-0"><a href={x.href} class="flex items-center justify-between gap-3 px-4 py-2.5 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{x.name}</span><span class="label">{x.sub}</span></span><span class="num text-xs">{grams(x.stock)}</span></a></li>
    {:else}
     <li class="label px-4 py-3">Every product in stock sold in the last 90 days.</li>
    {/each}
   </ul>
   {@render more('slow', slow.length)}
  </section>
 </div>

 <!-- Low stock, Low racks & Sales by product group -->
 <div class="grid gap-6 lg:grid-cols-3">
  <section class="min-w-0 rounded-lg border">
   <div class="flex items-start justify-between gap-2 border-b px-4 py-3">{@render head(PackageX, 'Low stock', 'Range groups and products at or below their minimum, most urgent first.')}<Button variant="ghost" size="sm" disabled={!low.length} onclick={lowPDF}><FileDown data-icon="inline-start" />PDF</Button></div>
   <ul>
    {#each cap('low', low) as r (r.key)}
     <li class="border-b last:border-0"><a href={r.href} class="flex items-center justify-between gap-3 px-4 py-2.5 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{r.name}</span><span class="label">{r.label}</span></span><span class="flex shrink-0 flex-col items-end gap-1"><PriorityBadge held={r.held} min={r.min} /><span class="num text-xs">{grams(r.held)} of {grams(r.min)}</span></span></a></li>
    {:else}
     <li class="label px-4 py-3">All stock is above its minimum.</li>
    {/each}
   </ul>
   {@render more('low', low.length)}
  </section>
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(Warehouse, 'Low racks', 'Racks at or below their low weight. Lightest first.')}</div>
   <ul>
    {#each cap('racks', lowRacks) as r (r.id)}
     <li class="border-b last:border-0"><a href={`/racks/${r.id}?fill=1`} class="flex items-center justify-between gap-3 px-4 py-2.5 hover:bg-muted"><span class="min-w-0"><span class="block truncate font-medium">{r.name}</span><span class="label">{r.code}</span></span><span class="num text-xs">{grams(r.weightMg)} of {grams(r.limitMg)}</span></a></li>
    {:else}
     <li class="label px-4 py-3">{settings.rackLowMg || records.some(r => r.kind === 'racks' && r.minStockMg) ? 'No rack is low.' : 'Set a low rack weight in Settings, Racks.'}</li>
    {/each}
   </ul>
   {@render more('racks', lowRacks.length)}
  </section>
  <section class="min-w-0 rounded-lg border">
   <div class="border-b px-4 py-3">{@render head(TrendingUp, 'Sales by product group', `In ${periodLabel} by ${activeMeasure}${activeMeasure === 'amount' ? ', before tax' : ''}.`)}</div>
   {#if byGroup.length}
    {@const max = byGroup[0].value}
    <ul class="grid gap-3 p-4">
     {#each cap('groups', byGroup) as r (r.name)}
      <li class="grid gap-1"><div class="flex justify-between gap-3"><span class="truncate">{r.name}</span><span class="tabular-nums">{show(r.value)}</span></div><span class="block h-1.5 overflow-hidden rounded-full bg-muted"><span class="block h-full rounded-full bg-black" style:width={`${(r.value / max) * 100}%`}></span></span></li>
     {/each}
    </ul>
    {@render more('groups', byGroup.length)}
   {:else}
    <p class="label px-4 py-3">No sales in this period.</p>
   {/if}
  </section>
 </div>
</div>
