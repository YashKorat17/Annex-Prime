<script lang="ts">
 import { tick, untrack } from 'svelte';
 import { api, type Reply } from '$lib/api';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Table from '$lib/components/ui/table';
 import * as Tabs from '$lib/components/ui/tabs';
 import { checkMelt, enough, guessMelt, type MeltCheck, type MeltGuess, type WeighedMelt } from '$lib/meltcheck';
 import { go, route } from '$lib/router.svelte';
 import { toast } from 'svelte-sonner';
 import MeltLosses from './MeltLosses.svelte';
 import PurityEstimate, { blankEstimate, draftOf, type EstimateDraft, type MeltEstimate } from './PurityEstimate.svelte';
 import { Flame, Plus, Sparkles, Trash2, ArrowLeft, Calculator, Layers, Coins, CheckCircle2, AlertTriangle, Search, FolderPlus, Scale, TrendingDown, Wand2, RefreshCw } from '@lucide/svelte';
 import { grams, signedGrams, percent, dateLabel, today, isImitation, metalStock, uid, metalSetting, settingsOf, metalsOfRecord } from '$lib/types';

 interface MeltInput { id: string; label: string; kind: 'metal'|'fine'|'alloy'; weightMg: number; touchBps: number; fineMg: number; deductStock: boolean; commodityId?: string }
 interface MeltGroup { id: string; name: string; notes?: string; totalWeightMg: number; totalPieces: number; itemCount: number }
 interface MeltPlanItem { id: string; groupId?: string; productId?: string; productName: string; dieName: string; weightMg: number; pieces: number; notes?: string }
 interface FineSuggestion {
  mode: string; fineTouchBps: number; targetWeightMg: number; targetFineMg: number;
  fineNeededMg: number; alloyNeededMg: number; minFineForTouchMg: number; alloyForTouchMg: number;
  resultingWeightMg: number; excessAlloyMg: number; excessFineMg: number; stockShortMg: number;
 }
 interface MeltCalc {
  totalInputMg: number; totalInputFineMg: number; totalStockDeductedMg: number; mixTouchBps: number;
  planTotalMg: number; planTotalPieces: number; weightDiffMg: number; lossPctBps: number;
  targetWeightDiffMg: number; availableStockMg: number; suggestion: FineSuggestion;
 }
 interface MeltBatch {
  id: string; metal: string; code: string; name: string; date: string; status: 'planning'|'melting'|'completed';
  targetTouchBps: number; fineTouchBps: number; targetWeightMg: number; postMeltMg: number; actualTouchBps: number;
  notes?: string; inputs: MeltInput[]; groups: MeltGroup[]; planItems: MeltPlanItem[];
  createdAt: string; updatedAt: string; calc: MeltCalc;
 }
 interface DieStat { dieName: string; count: number; totalWeightMg: number; avgWeightMg: number; avgPieces: number; lastDate: string }
 interface ProductDieSug { productName: string; productId: string; totalUses: number; dies: DieStat[] }
 interface DieProductSug { dieName: string; totalUses: number; products: { productName: string; productId: string; count: number; avgWeightMg: number }[] }
 interface SuggestedGroupItem { productId: string; productName: string; dieName: string; avgWeightMg: number; avgPieces: number; count: number }
 interface SuggestedGroup { name: string; source: string; count: number; totalAvgWeightMg: number; lastDate: string; items: SuggestedGroupItem[] }
 interface MeltSuggestions {
  batchesAnalyzed: number; productDies: ProductDieSug[]; dieProducts: DieProductSug[];
  groups: SuggestedGroup[]; dies: string[]; touches: { touchBps: number; count: number }[];
  products: { id: string; name: string; code: string }[];
  weighed: WeighedMelt[];
 }

 let { store, writable = true }: { store: WorkspaceStore; writable?: boolean } = $props();

 const statusLabels: Record<MeltBatch['status'], string> = { planning: 'Planning', melting: 'Melting', completed: 'Completed' };
 const statusClass: Record<MeltBatch['status'], string> = {
  planning: 'bg-zinc-100 text-zinc-700',
  melting: 'bg-amber-500/15 text-amber-800',
  completed: 'bg-emerald-500/15 text-emerald-700',
 };
 const commonTouches = [9160, 8350, 7500, 7000, 9950, 9990];

 let unit = $derived(metalSetting(store.settings, store.metal).unit);
 let mult = $derived(unit === 'kg' ? 1_000_000 : 1_000);
 let unitLabel = $derived(unit === 'kg' ? 'kg' : 'g');
 let dec = $derived(metalSetting(store.settings, store.metal).decimals);
 let imitation = $derived(isImitation(settingsOf(store.company), store.metal));

 const mgToStr = (mg: number) => mg ? String(Number((mg / mult).toFixed(unit === 'kg' ? 6 : Math.max(dec, 3)))) : '';
 const strToMg = (s: string) => { const n = Number(s); return Number.isFinite(n) && n > 0 ? Math.round(n * mult) : 0; };
 const bpsToStr = (b: number) => b ? String(Number((b / 100).toFixed(2))) : '';
 const strToBps = (s: string) => { const n = Number(s); return Number.isFinite(n) && n >= 0 ? Math.min(10000, Math.round(n * 100)) : 0; };
 const halfAway = (num: number, den: number) => den <= 0 ? 0 : Math.floor((num + den / 2) / den);

 // List view state. The list comes 15 batches at a time, newest first (next: where the following ones start), so the server says how
 // many each tab has and what all of the metal's batches come to.
 const pageSize = 15;
 const tabs = [['all', 'All'], ['planning', 'Planning'], ['melting', 'Melting'], ['completed', 'Completed']] as const;
 type Counts = Record<(typeof tabs)[number][0], number>;
 let batches = $state.raw<MeltBatch[]>([]);
 let next = $state('');
 let counts = $state.raw<Counts | null>(null);
 let totals = $state.raw<{ active: number; totalLossMg: number; weighedMg: number; totalFineUsedMg: number } | null>(null);
 let sug = $state<MeltSuggestions | null>(null);
 let loading = $state(false);
 let saving = $state(false);
 let search = $state('');
 let statusFilter = $state('');
 let loadErr = $state('');

 // Editor state (null = list view; object = creating/editing batch)
 let draft = $state<MeltBatch | null>(null);
 let isNew = $state(false);
 let dirty = $state(false);
 // The open tab of a batch: melting first (v2.13), on a new batch and on every one that is opened. Planning is a press away.
 let activePart = $state<string>('melt');
 // The columns of a melting input's line where there is room for one (the names above it use the same).
 const meltCols = '@3xl:grid-cols-[6.5rem_minmax(6rem,1fr)_8.5rem_6rem_6.5rem_3.5rem_2.25rem]';
 let newGroupName = $state('');
 let suggestOpen = $state(false);
 let suggestFilter = $state('');
 let deleteTarget = $state<MeltBatch | null>(null);
 // The purity estimator, open in place of the list, and the estimate on it, which is kept while this page is open.
 let estimating = $state(false);
 let estimate = $state<EstimateDraft>(blankEstimate());
 // What the meltings lose, open in place of the list.
 let analysing = $state(false);
 // The products to choose from are the workspace's own list, which loads when the Planning tab is first opened and stays current.
 let productsLoading = $derived(!store.has(['products']));
 $effect(() => { if (draft && activePart === 'plan') untrack(() => void store.need(['products']).catch(e => toast.error((e as Error).message))); });
 let openPickerId = $state('');
 let lastChangedRowId = $state('');
 let lastChangedNote = $state('');

 // The products in memory, then the names earlier batches were made of.
 let productChoices = $derived.by(() => {
  const m = store.metal.toLowerCase();
  const seen = new Set<string>();
  const out: { id: string; name: string; code: string; purity: string; stockMg: number }[] = [];
  const add = (p: { id: string; name: string; code: string; purity: string; stockMg: number }) => {
   if (!p.name.trim()) return;
   const key = p.id || p.name.trim().toLowerCase();
   if (seen.has(key)) return;
   seen.add(key);
   out.push(p);
  };
  for (const r of store.records) {
   if (r.kind !== 'products') continue;
   const ms = metalsOfRecord(r).map(x => x.toLowerCase());
   if (ms.length && !ms.includes(m)) continue;
   const stk = (r.stocks ?? []).reduce((s, x) => s + (x.weightMg || 0), 0) || r.weightMg || 0;
   add({ id: r.id, name: r.name, code: r.code || '', purity: r.purity || '', stockMg: stk });
  }
  for (const p of sug?.products ?? []) {
   add({ id: p.id, name: p.name, code: p.code || '', purity: '', stockMg: 0 });
  }
  out.sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
  return out;
 });

 function matchingProducts(query: string) {
  const q = query.trim().toLowerCase();
  if (!q) return productChoices.slice(0, 40);
  return productChoices.filter(p => p.name.toLowerCase().includes(q) || p.code.toLowerCase().includes(q) || p.purity.toLowerCase().includes(q)).slice(0, 40);
 }

 // Stock from live store company (auto updates after save/add-fine)
 let liveStockMg = $derived(metalStock(store.company, store.metal));

 // Exact local calculation mirroring Rust's compute_calc for zero-latency keystroke feedback.
 function calcForBatch(b: MeltBatch | null, stockMg: number): MeltCalc {
  const emptySug: FineSuggestion = { mode: 'balanced', fineTouchBps: 10000, targetWeightMg: 0, targetFineMg: 0, fineNeededMg: 0, alloyNeededMg: 0, minFineForTouchMg: 0, alloyForTouchMg: 0, resultingWeightMg: 0, excessAlloyMg: 0, excessFineMg: 0, stockShortMg: 0 };
  if (!b) return { totalInputMg: 0, totalInputFineMg: 0, totalStockDeductedMg: 0, mixTouchBps: 0, planTotalMg: 0, planTotalPieces: 0, weightDiffMg: 0, lossPctBps: 0, targetWeightDiffMg: 0, availableStockMg: stockMg, suggestion: emptySug };
  let totalIn = 0, totalFine = 0, stockDed = 0;
  for (const x of b.inputs) {
   const fm = x.kind === 'alloy' ? 0 : halfAway(x.weightMg * x.touchBps, 10000);
   totalIn += x.weightMg;
   totalFine += fm;
   if (x.deductStock && x.kind !== 'alloy') stockDed += fm;
  }
  const mixTouch = totalIn > 0 ? halfAway(totalFine * 10000, totalIn) : 0;
  let planTotal = 0, planPcs = 0;
  for (const it of b.planItems) { planTotal += it.weightMg; planPcs += it.pieces; }
  const diff = b.postMeltMg > 0 && totalIn > 0 ? b.postMeltMg - totalIn : 0;
  const lossPct = b.postMeltMg > 0 && totalIn > 0 ? halfAway(Math.abs(diff) * 10000, totalIn) : 0;
  const t = Math.max(0, Math.min(10000, b.targetTouchBps));
  const tf = b.fineTouchBps > t && b.fineTouchBps <= 10000 ? b.fineTouchBps : 10000;
  const effW = b.targetWeightMg > 0 ? b.targetWeightMg : planTotal;
  const s: FineSuggestion = { ...emptySug, fineTouchBps: tf, targetWeightMg: effW, resultingWeightMg: totalIn };
  if (t > 0) {
   const numFine = totalIn * t - totalFine * 10000;
   const denFine = tf - t;
   const minFine = numFine > 0 && denFine > 0 ? Math.floor((numFine + denFine / 2) / denFine) : 0;
   const alloyForTouch = numFine < 0 ? Math.max(0, halfAway(totalFine * 10000, t) - totalIn) : 0;
   s.minFineForTouchMg = minFine;
   s.alloyForTouchMg = alloyForTouch;
   if (effW > 0) {
    const targetFine = halfAway(effW * t, 10000);
    s.targetFineMg = targetFine;
    const df = targetFine - totalFine;
    const dw = effW - totalIn;
    if (df === 0 && dw === 0) {
     s.mode = 'balanced';
     s.resultingWeightMg = totalIn;
    } else if (df >= 0) {
     const fineWtNeeded = tf === 10000 ? df : halfAway(df * 10000, tf);
     const alloyNeeded = dw - fineWtNeeded;
     if (alloyNeeded >= 0) {
      s.mode = 'exact_possible';
      s.fineNeededMg = fineWtNeeded;
      s.alloyNeededMg = alloyNeeded;
      s.resultingWeightMg = effW;
     } else {
      s.mode = 'alloy_over';
      s.fineNeededMg = minFine;
      s.excessAlloyMg = -alloyNeeded;
      s.resultingWeightMg = totalIn + minFine;
     }
    } else {
     s.mode = 'fine_over';
     s.excessFineMg = -df;
     s.resultingWeightMg = totalIn + alloyForTouch;
    }
   } else if (minFine > 0) {
    s.mode = 'need_fine_only';
    s.fineNeededMg = minFine;
    s.resultingWeightMg = totalIn + minFine;
   } else if (alloyForTouch > 0) {
    s.mode = 'need_alloy_only';
    s.alloyNeededMg = alloyForTouch;
    s.resultingWeightMg = totalIn + alloyForTouch;
   }
   const checkFine = s.fineNeededMg > 0 ? s.fineNeededMg : 0;
   const checkPure = tf === 10000 ? checkFine : halfAway(checkFine * tf, 10000);
   if (checkPure > stockMg) s.stockShortMg = checkPure - stockMg;
  }
  return { totalInputMg: totalIn, totalInputFineMg: totalFine, totalStockDeductedMg: stockDed, mixTouchBps: mixTouch, planTotalMg: planTotal, planTotalPieces: planPcs, weightDiffMg: diff, lossPctBps: lossPct, targetWeightDiffMg: effW > 0 ? totalIn - effW : 0, availableStockMg: stockMg, suggestion: s };
 }

 let liveCalc = $derived.by<MeltCalc>(() => calcForBatch(draft, liveStockMg));
 // What goes into the melt, row by row: the mix after each row (weight, fine, touch), and by kind (metal, fine, alloy)
 // with what each takes from the fine stock, so adding a metal, fine or alloy shows at once what it did to the mix.
 let running = $derived.by(() => {
  let wt = 0, fine = 0;
  return (draft?.inputs ?? []).map(x => { wt += x.weightMg; fine += x.kind === 'alloy' ? 0 : halfAway(x.weightMg * x.touchBps, 10000); return { wt, fine, touch: wt > 0 ? Math.round(fine * 10000 / wt) : 0 }; });
 });
 let byKind = $derived(([['metal', 'Metal / scrap'], ['fine', 'Fine'], ['alloy', 'Alloy']] as const).map(([k, label]) => {
  const rows = (draft?.inputs ?? []).filter(x => x.kind === k);
  const wt = rows.reduce((t, x) => t + x.weightMg, 0), fine = rows.reduce((t, x) => t + (k === 'alloy' ? 0 : halfAway(x.weightMg * x.touchBps, 10000)), 0);
  return { k, label, rows: rows.length, wt, fine, fromStock: rows.filter(x => x.deductStock && k !== 'alloy').reduce((t, x) => t + halfAway(x.weightMg * x.touchBps, 10000), 0) };
 }).filter(x => x.rows));

 function describeNextNeed(c: MeltCalc, targetTouchBps: number): string {
  const s = c.suggestion;
  if (targetTouchBps <= 0) return 'Set target purity % to calculate fine / alloy requirements';
  if (s.mode === 'balanced') return c.totalInputMg > 0 ? `Balanced at ${percent(targetTouchBps)}${s.targetWeightMg ? ` (${grams(s.targetWeightMg)})` : ''}` : 'Enter metal weight to calculate requirements';
  const f = s.fineNeededMg || s.minFineForTouchMg;
  const a = s.alloyNeededMg || s.alloyForTouchMg;
  if (s.mode === 'exact_possible') {
   const parts: string[] = [];
   if (f > 0) parts.push(`${grams(f)} fine`);
   if (a > 0) parts.push(`${grams(a)} alloy`);
   return parts.length ? `Next required: ${parts.join(' + ')} → ${grams(s.targetWeightMg)} @ ${percent(targetTouchBps)}` : `Balanced at ${percent(targetTouchBps)}`;
  }
  if (s.mode === 'need_fine_only') return `Next required: ${grams(f)} fine → ${grams(s.resultingWeightMg)} @ ${percent(targetTouchBps)}`;
  if (s.mode === 'need_alloy_only') return `Next required: ${grams(a)} alloy → ${grams(s.resultingWeightMg)} @ ${percent(targetTouchBps)}`;
  if (s.mode === 'alloy_over') return `Alloy over by ${grams(s.excessAlloyMg)} · Next required: ${grams(s.minFineForTouchMg)} fine → ${grams(s.resultingWeightMg)} @ ${percent(targetTouchBps)}`;
  return `Fine over by ${grams(s.excessFineMg)} · Next required: ${grams(s.alloyForTouchMg)} alloy → ${grams(s.resultingWeightMg)} @ ${percent(targetTouchBps)}`;
 }

 let groupTotals = $derived.by(() => {
  const map = new Map<string, { wt: number; pcs: number; count: number }>();
  if (!draft) return map;
  for (const it of draft.planItems) {
   const k = it.groupId || '';
   const cur = map.get(k) ?? { wt: 0, pcs: 0, count: 0 };
   cur.wt += it.weightMg; cur.pcs += it.pieces; cur.count += 1;
   map.set(k, cur);
  }
  return map;
 });

 // The weight after melting is compared with everything that went in, so without either of the two there is no difference to show.
 let weighed = $derived(!!draft && draft.postMeltMg > 0 && liveCalc.totalInputMg > 0);

 // Whether that difference is like the ones of the earlier meltings, for the open batch and for each one in the list.
 let check = $derived(weighed && draft && sug ? checkMelt(draft.id, liveCalc.totalInputMg, liveCalc.weightDiffMg, sug.weighed) : null);
 let checks = $derived.by(() => {
  const out = new Map<string, MeltCheck>();
  if (sug) for (const b of batches) if (b.postMeltMg > 0 && b.calc.totalInputMg > 0) out.set(b.id, checkMelt(b.id, b.calc.totalInputMg, b.calc.weightDiffMg, sug.weighed));
  return out;
 });
 // Before it is weighed after the melt: what a batch will likely lose, by the same earlier meltings, for the open one and in the list.
 let guess = $derived(draft && !weighed && liveCalc.totalInputMg > 0 && sug ? guessMelt(draft.id, liveCalc.totalInputMg, sug.weighed) : null);
 let guesses = $derived.by(() => {
  const out = new Map<string, MeltGuess>();
  if (sug) for (const b of batches) if (!(b.postMeltMg > 0) && b.calc.totalInputMg > 0) { const g = guessMelt(b.id, b.calc.totalInputMg, sug.weighed); if (g.ready) out.set(b.id, g); }
  return out;
 });
 const checkLabels: Record<MeltCheck['state'], string> = { ok: 'OK', high: 'Too big', gain: 'Check weights', few: '' };
 const checkText: Record<MeltCheck['state'], string> = { ok: 'text-emerald-700', high: 'text-red-700', gain: 'text-amber-800', few: 'text-muted-foreground' };
 const checkBox: Record<MeltCheck['state'], string> = { ok: 'border-emerald-200 bg-emerald-50', high: 'border-red-200 bg-red-50', gain: 'border-amber-200 bg-amber-50', few: 'bg-zinc-50/70' };
 const share = (diffMg: number, inputMg: number) => percent(halfAway(Math.abs(diffMg) * 10000, inputMg));

 let ungrouped = $derived(draft ? draft.planItems.filter(it => !it.groupId || !draft!.groups.some(g => g.id === it.groupId)) : []);

 let touchPresets = $derived.by(() => {
  const seen = new Set<number>();
  const out: number[] = [];
  for (const t of sug?.touches ?? []) { if (!seen.has(t.touchBps)) { seen.add(t.touchBps); out.push(t.touchBps); } }
  for (const t of commonTouches) { if (!seen.has(t)) { seen.add(t); out.push(t); } }
  return out.slice(0, 8);
 });

 let filteredSugGroups = $derived.by(() => {
  const q = suggestFilter.trim().toLowerCase();
  const list = sug?.groups ?? [];
  return q ? list.filter(g => g.name.toLowerCase().includes(q) || g.items.some(i => i.productName.toLowerCase().includes(q) || i.dieName.toLowerCase().includes(q))) : list;
 });

 let filteredProdDies = $derived.by(() => {
  const q = suggestFilter.trim().toLowerCase();
  const list = sug?.productDies ?? [];
  return q ? list.filter(p => p.productName.toLowerCase().includes(q) || p.dies.some(d => d.dieName.toLowerCase().includes(q))) : list;
 });

 function topDiesFor(productName: string): DieStat[] {
  const k = productName.trim().toLowerCase();
  if (!k || !sug) return [];
  const match = sug.productDies.find(p => p.productName.toLowerCase() === k)
   ?? sug.productDies.find(p => p.productName.toLowerCase().includes(k));
  return match?.dies ?? [];
 }

 // Only the newest answer counts: one asked for before the tab or the search changed is dropped.
 let asked = 0;
 async function loadList(from = '', limit = pageSize) {
  if (imitation) { batches = []; next = ''; counts = null; totals = null; return; }
  const n = ++asked;
  loading = true; loadErr = '';
  try {
   const r = await api<Reply<MeltBatch[]> & { next?: string; counts?: Counts; summary?: NonNullable<typeof totals> }>(`/melting?${new URLSearchParams({ metal: store.metal, status: statusFilter, q: search.trim(), limit: String(limit), after: from })}`);
   if (n !== asked) return;
   batches = from ? [...batches, ...r.data] : r.data ?? [];
   next = r.next ?? '';
   if (r.counts) counts = r.counts;
   if (r.summary) totals = r.summary;
  } catch (e) {
   if (n === asked) loadErr = (e as Error).message;
  } finally {
   if (n === asked) loading = false;
  }
 }

 // What earlier batches teach (dies, groups, weights before and after). The list does not wait for it.
 async function loadSuggestions() {
  const metal = store.metal;
  if (imitation) { sug = null; return; }
  try {
   const r = await api<Reply<MeltSuggestions>>(`/melting/suggestions?metal=${encodeURIComponent(metal)}`);
   if (metal === store.metal) sug = r.data ?? null;
  } catch (e) {
   if (metal === store.metal) loadErr = (e as Error).message;
  }
 }

 // After a change the list is read again as far as it was open, up to the hundred the server gives at once.
 async function loadAll() {
  await loadList('', Math.min(100, Math.max(pageSize, batches.length)));
  await loadSuggestions();
 }

 let typing: ReturnType<typeof setTimeout> | undefined;
 const searched = () => { clearTimeout(typing); typing = setTimeout(() => void loadList(), 250); };
 $effect(() => () => clearTimeout(typing));

 let lastMetal = '';
 $effect(() => {
  const m = store.metal;
  if (m !== lastMetal) untrack(() => {
   lastMetal = m;
   draft = null;
   // The estimate goes with its metal: one metal is weighed in grams, another may be in kilos. So does the search, as the totals
   // above the list come without one.
   estimating = false; analysing = false; estimate = blankEstimate();
   search = ''; batches = []; next = ''; counts = null; totals = null; sug = null;
   void loadAll();
  });
 });

 $effect(() => {
  const c = (store.changes.melting ?? 0) + (store.changes.records ?? 0);
  if (c > 0) untrack(() => { if (!draft) void loadAll(); });
 });

 // ?estimate=<id> opens a saved estimate (a product's page links to it), in the metal it is of.
 $effect(() => {
  const id = route.query.get('estimate') ?? '';
  if (id) untrack(() => { go('/melting', true); void openSaved(id); });
 });
 async function openSaved(id: string) {
  try {
   const e = (await api<Reply<MeltEstimate>>(`/melting/estimates/${encodeURIComponent(id)}`)).data;
   if (e.metal !== store.metal) { store.setMetal(e.metal); await tick(); }
   if (e.metal !== store.metal) { toast.error(`This estimate is of ${e.metal}, which your company no longer uses`); return; }
   draft = null; analysing = false;
   estimate = draftOf(e, metalSetting(store.settings, e.metal).unit);
   estimating = true;
  } catch (e) {
   toast.error((e as Error).message);
  }
 }

 function startNewBatch() {
  const now = new Date().toISOString();
  draft = {
   id: '', metal: store.metal, code: 'NEW', name: '', date: today(), status: 'planning',
   targetTouchBps: sug?.touches?.[0]?.touchBps || 9160, fineTouchBps: 10000,
   targetWeightMg: 0, postMeltMg: 0, actualTouchBps: 0, notes: '',
   inputs: [{ id: uid(), label: 'Scrap / Metal', kind: 'metal', weightMg: 0, touchBps: 9160, fineMg: 0, deductStock: false }],
   groups: [], planItems: [], createdAt: now, updatedAt: now, calc: liveCalc,
  };
  isNew = true; dirty = true; activePart = 'melt'; lastChangedRowId = ''; lastChangedNote = '';
 }

 async function openBatch(id: string) {
  try {
   const r = await api<Reply<MeltBatch>>(`/melting/${id}`);
   draft = structuredClone(r.data);
   isNew = false; dirty = false; activePart = 'melt'; lastChangedRowId = ''; lastChangedNote = '';
   scrollTo({ top: 0 });
  } catch (e) {
   toast.error((e as Error).message);
  }
 }

 function updateRowHint(row: MeltInput) {
  if (!draft) return;
  const c = calcForBatch(draft, liveStockMg);
  lastChangedRowId = row.id;
  lastChangedNote = row.weightMg > 0 ? describeNextNeed(c, draft.targetTouchBps) : '';
 }

 function addInputRow(kind: MeltInput['kind'], weightMg = 0, touchBps = 0, deductStock = false, label = '') {
  if (!draft) return;
  const cur = calcForBatch(draft, liveStockMg);
  const autoWt = weightMg > 0 ? weightMg
   : kind === 'fine' ? (cur.suggestion.fineNeededMg || cur.suggestion.minFineForTouchMg)
   : kind === 'alloy' ? (cur.suggestion.alloyNeededMg || cur.suggestion.alloyForTouchMg)
   : 0;
  const tb = touchBps || (kind === 'alloy' ? 0 : kind === 'fine' ? (draft.fineTouchBps || 10000) : draft.targetTouchBps);
  const lbl = label || (kind === 'fine' ? 'Fine' : kind === 'alloy' ? 'Alloy' : 'Scrap / Metal');
  const row: MeltInput = { id: uid(), label: lbl, kind, weightMg: autoWt > 0 ? autoWt : 0, touchBps: tb, fineMg: 0, deductStock };
  draft.inputs = [...draft.inputs, row];
  dirty = true;
  const next = calcForBatch(draft, liveStockMg);
  const msg = describeNextNeed(next, draft.targetTouchBps);
  lastChangedRowId = row.id;
  lastChangedNote = row.weightMg > 0 ? msg : '';
  // What the row did to the mix, said as it is added: its weight and fine, the mix now, and what is needed next.
  if (row.weightMg > 0) toast.info(`${lbl} ${grams(row.weightMg)}${kind === 'alloy' ? '' : ` @ ${percent(tb)} = ${grams(halfAway(row.weightMg * tb, 10000))} fine`}${row.deductStock ? ' from stock' : ''} · mix now ${grams(next.totalInputMg)} @ ${percent(next.mixTouchBps)} · ${msg}`);
 }

 function removeInputRow(id: string) {
  if (!draft) return;
  draft.inputs = draft.inputs.filter(x => x.id !== id);
  dirty = true;
 }

 function addGroup(name = '') {
  if (!draft) return;
  const clean = (name || newGroupName).trim();
  if (!clean) return;
  const g: MeltGroup = { id: uid(), name: clean, totalWeightMg: 0, totalPieces: 0, itemCount: 0 };
  draft.groups = [...draft.groups, g];
  if (!name) newGroupName = '';
  dirty = true;
  return g;
 }

 function removeGroup(gid: string) {
  if (!draft) return;
  draft.groups = draft.groups.filter(g => g.id !== gid);
  draft.planItems = draft.planItems.map(it => it.groupId === gid ? { ...it, groupId: '' } : it);
  dirty = true;
 }

 function addPlanItem(groupId = '', seed?: Partial<MeltPlanItem>) {
  if (!draft) return;
  draft.planItems = [...draft.planItems, {
   id: uid(), groupId, productId: seed?.productId ?? '', productName: seed?.productName ?? '',
   dieName: seed?.dieName ?? '', weightMg: seed?.weightMg ?? 0, pieces: seed?.pieces ?? 0, notes: seed?.notes ?? '',
  }];
  dirty = true;
 }

 function removePlanItem(id: string) {
  if (!draft) return;
  draft.planItems = draft.planItems.filter(x => x.id !== id);
  dirty = true;
 }

 function onProductChange(it: MeltPlanItem, val: string) {
  it.productName = val;
  const found = productChoices.find(p => p.name.toLowerCase() === val.trim().toLowerCase());
  it.productId = found?.id ?? '';
  dirty = true;
 }

 function pickProduct(it: MeltPlanItem, p: { id: string; name: string; code: string }) {
  it.productId = p.id;
  it.productName = p.name;
  const td = topDiesFor(p.name);
  if (td.length && !it.dieName) {
   it.dieName = td[0].dieName;
   if (!it.weightMg && td[0].avgWeightMg) it.weightMg = td[0].avgWeightMg;
   if (!it.pieces && td[0].avgPieces) it.pieces = td[0].avgPieces;
  }
  openPickerId = '';
  dirty = true;
 }

 function applySuggestedGroup(sg: SuggestedGroup) {
  if (!draft) return;
  let g = draft.groups.find(x => x.name.toLowerCase() === sg.name.toLowerCase());
  if (!g) g = addGroup(sg.name);
  const gid = g?.id ?? '';
  for (const item of sg.items) {
   addPlanItem(gid, { productId: item.productId, productName: item.productName, dieName: item.dieName, weightMg: item.avgWeightMg, pieces: item.avgPieces });
  }
  suggestOpen = false; activePart = 'plan';
  toast.success(`Added group "${sg.name}" (${sg.items.length} items)`);
 }

 function applyProductDie(p: ProductDieSug, d: DieStat) {
  if (!draft) return;
  const gid = draft.groups[0]?.id ?? '';
  addPlanItem(gid, { productId: p.productId, productName: p.productName, dieName: d.dieName, weightMg: d.avgWeightMg, pieces: d.avgPieces });
  activePart = 'plan';
  toast.success(`Added ${p.productName} · ${d.dieName}`);
 }

 function applySuggestedAlloy() {
  if (!draft) return;
  const a = liveCalc.suggestion.alloyNeededMg || liveCalc.suggestion.alloyForTouchMg;
  if (a <= 0) return;
  addInputRow('alloy', a, 0, false, 'Alloy (Suggested)');
  toast.info(`Added ${grams(a)} alloy row — click Save to store`);
 }

 // The Save button closes the batch and shows the table of melting batches, with the saved one in it (v2.13). silent is a save on
 // the way to something else (adding fine from stock), which goes on with the batch open.
 async function saveBatch(silent = false): Promise<MeltBatch | null> {
  if (!draft || !writable) return null;
  saving = true;
  try {
   const payload = {
    metal: draft.metal,
    name: draft.name,
    date: draft.date,
    status: draft.status,
    targetTouchBps: draft.targetTouchBps,
    fineTouchBps: draft.fineTouchBps || 10000,
    targetWeightMg: draft.targetWeightMg,
    postMeltMg: draft.postMeltMg,
    actualTouchBps: draft.actualTouchBps,
    notes: draft.notes ?? '',
    inputs: draft.inputs.filter(x => x.weightMg > 0 || x.label.trim()).map(x => ({
     ...x, fineMg: x.kind === 'alloy' ? 0 : halfAway(x.weightMg * x.touchBps, 10000),
    })),
    groups: draft.groups.filter(g => g.name.trim()),
    planItems: draft.planItems.filter(it => it.productName.trim() || it.dieName.trim() || it.weightMg > 0),
   };
   const res = isNew
    ? await api<Reply<MeltBatch>>('/melting', 'POST', payload)
    : await api<Reply<MeltBatch>>(`/melting/${draft.id}`, 'PATCH', payload);
   const saved = res.data;
   isNew = false; dirty = false;
   if (silent) draft = structuredClone(saved);
   else {
    toast.success(res.message);
    // The table has it at once; loadAll below brings the rest of the list up to date.
    if (!statusFilter || saved.status === statusFilter) batches = [saved, ...batches.filter(b => b.id !== saved.id)];
    draft = null;
    scrollTo({ top: 0 });
   }
   // Keep live Metal Stock and list synchronized.
   void store.refresh().catch(() => {});
   void loadAll();
   return saved;
  } catch (e) {
   toast.error((e as Error).message);
   return null;
  } finally {
   saving = false;
  }
 }

 async function addSuggestedFineAndDeduct() {
  if (!draft || !writable) return;
  const fineWt = liveCalc.suggestion.fineNeededMg || liveCalc.suggestion.minFineForTouchMg;
  if (fineWt <= 0) { toast.info('No fine metal is currently required'); return; }
  // Ensure batch exists and current changes are saved before atomic add-fine call.
  if (isNew || dirty) {
   const saved = await saveBatch(true);
   if (!saved) return;
  }
  saving = true;
  try {
   const res = await api<Reply<MeltBatch>>(`/melting/${draft.id}/add-fine`, 'POST', {
    weightMg: fineWt,
    touchBps: draft.fineTouchBps || 10000,
    label: 'Fine Added (Suggested)',
    deductStock: true,
   });
   draft = structuredClone(res.data);
   dirty = false;
   toast.success(res.message);
   void store.refresh().catch(() => {});
   void loadAll();
  } catch (e) {
   toast.error((e as Error).message);
  } finally {
   saving = false;
  }
 }

 async function confirmDelete() {
  const t = deleteTarget;
  if (!t) return;
  deleteTarget = null;
  saving = true;
  try {
   const res = await api<Reply>(`/melting/${t.id}`, 'DELETE');
   toast.success(res.message);
   if (draft?.id === t.id) draft = null;
   void store.refresh().catch(() => {});
   await loadAll();
  } catch (e) {
   toast.error((e as Error).message);
  } finally {
   saving = false;
  }
 }
</script>

{#if imitation}
 <div class="mx-auto grid max-w-xl justify-items-center gap-3 rounded-xl border bg-white px-6 py-14 text-center">
  <Flame class="text-muted-foreground size-8"/>
  <p class="text-lg font-semibold">Melting Process is for precious metals</p>
  <p class="label">{store.metal} has no purity, fine or metal stock. Switch to Gold or Silver in the header to plan melting batches.</p>
 </div>
{:else if draft}
 <!-- Batch Detail / its two tabs -->
 {const sugCalc = $derived(liveCalc.suggestion)}
 <div class="grid gap-4">
  <div class="flex flex-wrap items-center gap-2">
   <Button variant="ghost" size="sm" onclick={() => { draft = null; void loadAll(); }}><ArrowLeft data-icon="inline-start"/>Batches</Button>
   <div class="min-w-0 flex-1">
    <div class="flex flex-wrap items-center gap-2">
     <h2 class="truncate text-lg font-semibold">{draft.code === 'NEW' ? 'New Melting Batch' : draft.code}{draft.name ? ` · ${draft.name}` : ''}</h2>
     <span class={['rounded-full px-2 py-0.5 text-xs font-medium', statusClass[draft.status]]}>{statusLabels[draft.status]}</span>
     {#if dirty}<span class="rounded-full bg-amber-50 px-2 py-0.5 text-xs font-medium text-amber-700">Unsaved changes</span>{/if}
    </div>
   </div>
   <div class="flex items-center gap-2">
    <Button variant="outline" size="sm" onclick={() => { suggestOpen = true; }}><Sparkles data-icon="inline-start"/>Suggest mode</Button>
    {#if !isNew && writable}<Button variant="outline" size="sm" class="text-red-700 hover:text-red-700" onclick={() => deleteTarget = draft}><Trash2 data-icon="inline-start"/>Delete</Button>{/if}
    {#if writable}<Button size="sm" disabled={saving} onclick={() => saveBatch(false)}>{saving ? 'Saving…' : isNew ? 'Create batch' : 'Save batch'}</Button>{/if}
   </div>
  </div>

  <!-- Batch Header Settings -->
  <section class="grid gap-3 rounded-xl border bg-white p-4">
   <div class="grid grid-cols-2 gap-3 lg:grid-cols-5">
    <label class="col-span-2 grid gap-1 text-xs font-medium lg:col-span-1">Batch name
     <Input placeholder="e.g. Morning 22K batch" bind:value={draft.name} oninput={() => dirty = true} disabled={!writable}/>
    </label>
    <label class="grid gap-1 text-xs font-medium">Date
     <Input type="date" bind:value={draft.date} oninput={() => dirty = true} disabled={!writable}/>
    </label>
    <label class="grid gap-1 text-xs font-medium">Status
     <NativeSelect bind:value={draft.status} onchange={() => dirty = true} disabled={!writable}>
      <option value="planning">Planning</option>
      <option value="melting">Melting</option>
      <option value="completed">Completed</option>
     </NativeSelect>
    </label>
    <label class="grid gap-1 text-xs font-medium">Target purity (%)
     <Input type="number" step="0.01" min="0" max="100" value={bpsToStr(draft.targetTouchBps)} oninput={e => { if (draft) { draft.targetTouchBps = strToBps(e.currentTarget.value); dirty = true; } }} disabled={!writable}/>
    </label>
    <label class="grid gap-1 text-xs font-medium">Manual target wt ({unitLabel}, opt)
     <Input type="number" step="any" min="0" placeholder={liveCalc.planTotalMg ? `Using plan ${mgToStr(liveCalc.planTotalMg)}` : 'Auto from plan'} value={mgToStr(draft.targetWeightMg)} oninput={e => { if (draft) { draft.targetWeightMg = strToMg(e.currentTarget.value); dirty = true; } }} disabled={!writable}/>
    </label>
   </div>
   <div class="flex flex-wrap items-center gap-1.5 text-xs">
    <span class="text-muted-foreground mr-1">Purity presets:</span>
    {#each touchPresets as tp (tp)}
     <button type="button" class={['rounded-full border px-2 py-0.5 font-medium transition', draft.targetTouchBps === tp ? 'border-black bg-black text-white' : 'hover:bg-muted']} onclick={() => { if (draft && writable) { draft.targetTouchBps = tp; dirty = true; } }}>{percent(tp)}</button>
    {/each}
    <span class="text-muted-foreground ml-auto">Fine purity:</span>
    {#each [10000, 9990, 9950] as fp (fp)}
     <button type="button" class={['rounded-full border px-2 py-0.5 font-medium transition', (draft.fineTouchBps || 10000) === fp ? 'border-black bg-black text-white' : 'hover:bg-muted']} onclick={() => { if (draft && writable) { draft.fineTouchBps = fp; dirty = true; } }}>{percent(fp)}</button>
    {/each}
   </div>
  </section>

  <!-- v1.84: planning and melting are two tabs, each as wide as the page (they stood side by side in half the width, with
       their fields shrunk to fit). The settings above and the totals below belong to both. -->
  <Tabs.Root bind:value={activePart}>
   <Tabs.List variant="line" class="no-scrollbar h-auto w-full justify-start gap-1 overflow-x-auto overflow-y-hidden border-b bg-transparent p-0" aria-label="Parts of the batch">
    <Tabs.Trigger value="melt" class="flex-none px-4 py-2.5 max-sm:flex-1"><Flame/>Melting<span class="rounded-full bg-muted px-1.5 text-xs tabular-nums">{draft.inputs.length}</span></Tabs.Trigger>
    <Tabs.Trigger value="plan" class="flex-none px-4 py-2.5 max-sm:flex-1"><Layers/>Planning<span class="rounded-full bg-muted px-1.5 text-xs tabular-nums">{draft.planItems.length}</span></Tabs.Trigger>
   </Tabs.List>
  </Tabs.Root>

  <!-- Live Summary Strip -->
  <div class="grid grid-cols-2 gap-3 lg:grid-cols-5">
   <div class="rounded-xl border bg-white p-3">
    <div class="label text-xs">Input weight</div>
    <div class="mt-0.5 text-lg font-semibold tabular-nums">{grams(liveCalc.totalInputMg)}</div>
    <div class="label text-xs">Mix purity {percent(liveCalc.mixTouchBps)}</div>
   </div>
   <div class="rounded-xl border bg-white p-3">
    <div class="label text-xs">Planning total</div>
    <div class="mt-0.5 text-lg font-semibold tabular-nums">{grams(liveCalc.planTotalMg)}</div>
    <div class="label text-xs">{draft.groups.length} groups · {liveCalc.planTotalPieces} pcs</div>
   </div>
   <div class="rounded-xl border bg-white p-3">
    <div class="label text-xs">Fine in mix</div>
    <div class="mt-0.5 text-lg font-semibold tabular-nums">{grams(liveCalc.totalInputFineMg)}</div>
    <div class="label text-xs">Target {percent(draft.targetTouchBps)}</div>
   </div>
   <div class="rounded-xl border bg-white p-3">
    <div class="label text-xs">Melting difference</div>
    <div class={['mt-0.5 text-lg font-semibold tabular-nums', liveCalc.weightDiffMg < 0 ? 'text-red-700' : liveCalc.weightDiffMg > 0 ? 'text-emerald-700' : '']}>{weighed ? signedGrams(liveCalc.weightDiffMg) : guess?.ready ? `≈ ${signedGrams(guess.usualMg)}` : '—'}</div>
    <div class="label text-xs">{weighed ? `${liveCalc.weightDiffMg > 0 ? 'Gain' : 'Loss'} ${percent(liveCalc.lossPctBps)}` : draft.postMeltMg > 0 ? 'Enter the input weight' : guess?.ready ? `Predicted ${share(guess.usualMg, liveCalc.totalInputMg)}` : 'Enter post-melt wt'}</div>
    {#if check && check.state !== 'few'}<div class={['text-xs font-semibold', checkText[check.state]]}>{checkLabels[check.state]}</div>{/if}
   </div>
   <div class="rounded-xl border bg-white p-3">
    <div class="label text-xs">{store.metal} fine stock</div>
    <div class="mt-0.5 text-lg font-semibold tabular-nums">{grams(liveStockMg)}</div>
    <div class="label text-xs">Deducted here: {grams(liveCalc.totalStockDeductedMg)}</div>
   </div>
  </div>

  <div class="grid gap-4">
   <!-- The Melting tab: weight, touch and differences -->
   {#if activePart === 'melt'}
    <section class="grid content-start gap-4 rounded-xl border bg-white p-4">
     <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex items-center gap-2"><Flame class="size-4 text-amber-600"/><h3 class="font-semibold">Melting weight and differences</h3></div>
      {#if writable}
       <div class="flex flex-wrap gap-1.5">
        <Button size="sm" variant="outline" onclick={() => addInputRow('metal')}><Plus data-icon="inline-start"/>Metal</Button>
        <Button size="sm" variant="outline" onclick={() => addInputRow('fine', 0, draft?.fineTouchBps || 10000, true)}><Coins data-icon="inline-start"/>Fine</Button>
        <Button size="sm" variant="outline" onclick={() => addInputRow('alloy', 0, 0, false)}>+ Alloy</Button>
       </div>
      {/if}
     </div>

     <!-- Fine Suggestion Banner -->
     <div class={['grid gap-2 rounded-lg border p-3 text-sm', sugCalc.mode === 'alloy_over' || sugCalc.mode === 'fine_over' ? 'border-amber-300 bg-amber-50/70' : sugCalc.mode === 'balanced' ? 'border-emerald-200 bg-emerald-50/70' : 'border-zinc-200 bg-zinc-50']}>
      <div class="flex items-center gap-2 font-medium">
       {#if sugCalc.mode === 'balanced'}
        <CheckCircle2 class="size-4 text-emerald-600"/>
        <span>Mix matches target purity {percent(draft.targetTouchBps)}{sugCalc.targetWeightMg ? ` and weight ${grams(sugCalc.targetWeightMg)}` : ''}</span>
       {:else if sugCalc.mode === 'exact_possible'}
        <Wand2 class="size-4 text-zinc-700"/>
        <span>Add <b>{grams(sugCalc.fineNeededMg)}</b> fine ({percent(sugCalc.fineTouchBps)}){sugCalc.alloyNeededMg > 0 ? ` + ${grams(sugCalc.alloyNeededMg)} alloy` : ''} to hit {grams(sugCalc.targetWeightMg)} @ {percent(draft.targetTouchBps)}</span>
       {:else if sugCalc.mode === 'need_fine_only'}
        <Wand2 class="size-4 text-zinc-700"/>
        <span>Add <b>{grams(sugCalc.minFineForTouchMg)}</b> fine ({percent(sugCalc.fineTouchBps)}) to reach {percent(draft.targetTouchBps)} (total {grams(sugCalc.resultingWeightMg)})</span>
       {:else if sugCalc.mode === 'need_alloy_only'}
        <Wand2 class="size-4 text-zinc-700"/>
        <span>Add <b>{grams(sugCalc.alloyNeededMg)}</b> alloy to bring mix down to {percent(draft.targetTouchBps)} (total {grams(sugCalc.resultingWeightMg)})</span>
       {:else if sugCalc.mode === 'alloy_over'}
        <AlertTriangle class="size-4 text-amber-700"/>
        <span>Existing alloy exceeds {grams(sugCalc.targetWeightMg)} @ {percent(draft.targetTouchBps)} by {grams(sugCalc.excessAlloyMg)}. To hit the purity, add <b>{grams(sugCalc.minFineForTouchMg)}</b> fine → {grams(sugCalc.resultingWeightMg)} total.</span>
       {:else}
        <AlertTriangle class="size-4 text-amber-700"/>
        <span>Existing fine exceeds target by {grams(sugCalc.excessFineMg)}. Add <b>{grams(sugCalc.alloyForTouchMg)}</b> alloy to reach {percent(draft.targetTouchBps)} ({grams(sugCalc.resultingWeightMg)} total).</span>
       {/if}
      </div>
       {#if sugCalc.stockShortMg > 0}
        <p class="text-xs text-red-700">Stock short by {grams(sugCalc.stockShortMg)} (available: {grams(liveStockMg)}).</p>
       {/if}
       {#if draft.targetTouchBps > 0 && liveCalc.totalInputMg > 0}
        <div class="flex flex-wrap items-center gap-x-3 gap-y-1 border-t border-black/10 pt-2 text-xs text-zinc-700">
         <span>Current: <b>{grams(liveCalc.totalInputMg)}</b> @ <b>{percent(liveCalc.mixTouchBps)}</b></span>
         <span>→</span>
         <span>After suggestion: <b>{grams(sugCalc.resultingWeightMg)}</b> @ <b>{percent(draft.targetTouchBps)}</b></span>
         {#if sugCalc.targetWeightMg > 0}
          <span class="ml-auto">Gap to target: <b>{signedGrams(liveCalc.totalInputMg - sugCalc.targetWeightMg)}</b></span>
         {/if}
        </div>
       {/if}
       {#if lastChangedNote}
        <p class="rounded bg-white/80 px-2 py-1 text-xs font-medium text-zinc-800 border border-black/10">Auto-suggest: {lastChangedNote}</p>
       {/if}
       {#if writable && ((sugCalc.fineNeededMg || sugCalc.minFineForTouchMg) > 0 || (sugCalc.alloyNeededMg || sugCalc.alloyForTouchMg) > 0)}
        <div class="flex flex-wrap gap-2 pt-1">
         {#if (sugCalc.fineNeededMg || sugCalc.minFineForTouchMg) > 0}
          <Button size="sm" disabled={saving} onclick={addSuggestedFineAndDeduct}>
           <Coins data-icon="inline-start"/>Add {grams(sugCalc.fineNeededMg || sugCalc.minFineForTouchMg)} Fine &amp; Deduct Stock
          </Button>
         {/if}
         {#if (sugCalc.alloyNeededMg || sugCalc.alloyForTouchMg) > 0}
          <Button size="sm" variant="outline" onclick={applySuggestedAlloy}>+ Add {grams(sugCalc.alloyNeededMg || sugCalc.alloyForTouchMg)} Alloy</Button>
         {/if}
        </div>
       {/if}
     </div>

     <!-- Input rows: a line each where there is room, else a card with a name over every field. -->
     <div class="@container">
      <div class="overflow-hidden rounded-lg border">
       <div class={['hidden gap-2 border-b bg-zinc-50 px-3 py-2 text-xs font-medium @3xl:grid', meltCols]}>
        <span>Type</span><span>Label</span><span class="text-right">Weight ({unitLabel})</span><span class="text-right">Purity %</span><span class="text-right">Fine</span><span class="text-center" title="Auto remove fine from company metal stock">Stock</span><span></span>
       </div>
       <div class="divide-y">
        {#each draft.inputs as row, ri (row.id)}
         {const rowFine = $derived(row.kind === 'alloy' ? 0 : halfAway(row.weightMg * row.touchBps, 10000))}
         {const after = $derived(running[ri])}
         <div class={['grid grid-cols-2 gap-x-2 gap-y-2.5 p-3', meltCols]}>
          <label class="grid content-start gap-1 text-xs font-medium"><span class="@3xl:sr-only">Type</span>
           <NativeSelect class="w-full" value={row.kind} onchange={e => {
            const k = e.currentTarget.value as MeltInput['kind'];
            row.kind = k;
            if (k === 'alloy') { row.touchBps = 0; row.deductStock = false; }
            else if (k === 'fine' && row.touchBps === 0) { row.touchBps = draft?.fineTouchBps || 10000; row.deductStock = true; }
            dirty = true;
            updateRowHint(row);
           }} disabled={!writable}>
            <option value="metal">Metal</option>
            <option value="fine">Fine</option>
            <option value="alloy">Alloy</option>
           </NativeSelect>
          </label>
          <label class="grid content-start gap-1 text-xs font-medium"><span class="@3xl:sr-only">Label</span>
           <Input placeholder="Scrap / bar" bind:value={row.label} oninput={() => dirty = true} disabled={!writable}/>
          </label>
          <label class="grid content-start gap-1 text-xs font-medium"><span class="@3xl:sr-only">Weight ({unitLabel})</span>
           <Input class="text-right font-medium tabular-nums" type="number" step="any" min="0" inputmode="decimal" placeholder="0" value={mgToStr(row.weightMg)} oninput={e => { row.weightMg = strToMg(e.currentTarget.value); dirty = true; updateRowHint(row); }} disabled={!writable}/>
          </label>
          <label class="grid content-start gap-1 text-xs font-medium"><span class="@3xl:sr-only">Purity %</span>
           <Input class="text-right font-medium tabular-nums" type="number" step="0.01" min="0" max="100" inputmode="decimal" value={row.kind === 'alloy' ? '0' : bpsToStr(row.touchBps)} oninput={e => { row.touchBps = strToBps(e.currentTarget.value); dirty = true; updateRowHint(row); }} disabled={!writable || row.kind === 'alloy'}/>
          </label>
          <div class="flex items-center gap-1.5 text-sm font-medium tabular-nums @3xl:h-9 @3xl:justify-end"><span class="text-muted-foreground text-xs font-normal @3xl:sr-only">Fine</span>{grams(rowFine)}</div>
          <div class="flex items-center justify-end gap-3 @3xl:contents">
           <span class="flex items-center gap-1.5 text-xs @3xl:h-9 @3xl:justify-center">
            {#if row.kind !== 'alloy'}
             <label class="flex items-center gap-1.5"><input type="checkbox" class="size-5 accent-black" bind:checked={row.deductStock} onchange={() => dirty = true} disabled={!writable} title="Deduct fine weight from metal stock on save"/><span class="@3xl:sr-only">From stock</span></label>
            {:else}
             <span class="text-muted-foreground @max-3xl:hidden">—</span>
            {/if}
           </span>
           {#if writable}<Button variant="ghost" size="icon" onclick={() => removeInputRow(row.id)} aria-label="Remove row"><Trash2/></Button>{:else}<span></span>{/if}
          </div>
          {#if (after && row.weightMg > 0) || (lastChangedRowId === row.id && lastChangedNote) || (writable && row.weightMg === 0 && ((row.kind === 'fine' && (sugCalc.fineNeededMg || sugCalc.minFineForTouchMg) > 0) || (row.kind === 'alloy' && (sugCalc.alloyNeededMg || sugCalc.alloyForTouchMg) > 0)))}
           <div class="col-span-full flex flex-wrap items-center gap-x-3 gap-y-1 text-xs">
            {#if after && row.weightMg > 0}<span class="text-muted-foreground tabular-nums">Mix after it: {grams(after.wt)} @ {percent(after.touch)} · {grams(after.fine)} fine</span>{/if}
            {#if lastChangedRowId === row.id && lastChangedNote}<span class="text-amber-800">{lastChangedNote}</span>{/if}
            {#if writable && row.weightMg === 0 && ((row.kind === 'fine' && (sugCalc.fineNeededMg || sugCalc.minFineForTouchMg) > 0) || (row.kind === 'alloy' && (sugCalc.alloyNeededMg || sugCalc.alloyForTouchMg) > 0))}
             {const fillMg = $derived(row.kind === 'fine' ? (sugCalc.fineNeededMg || sugCalc.minFineForTouchMg) : (sugCalc.alloyNeededMg || sugCalc.alloyForTouchMg))}
             <Button size="sm" variant="outline" onclick={() => { row.weightMg = fillMg; dirty = true; updateRowHint(row); }}>Use suggested {grams(fillMg)}</Button>
            {/if}
           </div>
          {/if}
         </div>
        {/each}
        {#if !draft.inputs.length}
         <p class="label p-6 text-center text-sm">No input rows yet. Add scrap metal, fine or alloy above.</p>
        {/if}
       </div>
      </div>
     </div>
     {#if byKind.length}
      <!-- The melt's inputs by kind, and the whole mix. -->
      <div class="grid gap-1 rounded-lg border p-3 text-xs">
       {#each byKind as x (x.k)}<div class="flex flex-wrap justify-between gap-x-3 tabular-nums"><span class="font-medium">{x.label} · {x.rows} row{x.rows === 1 ? '' : 's'}</span><span>{grams(x.wt)}{x.k === 'alloy' ? ' (no fine)' : ` · ${grams(x.fine)} fine${x.wt ? ` @ ${percent(Math.round(x.fine * 10000 / x.wt))}` : ''}`}{x.fromStock ? ` · ${grams(x.fromStock)} from stock` : ''}</span></div>{/each}
       <div class="flex flex-wrap justify-between gap-x-3 border-t pt-1 font-semibold tabular-nums"><span>Mix</span><span>{grams(liveCalc.totalInputMg)} @ {percent(liveCalc.mixTouchBps)} · {grams(liveCalc.totalInputFineMg)} fine{draft.targetTouchBps ? ` · target ${percent(draft.targetTouchBps)}` : ''}</span></div>
       {#if liveCalc.totalStockDeductedMg}<div class="label tabular-nums">Fine stock {grams(liveStockMg)} − {grams(liveCalc.totalStockDeductedMg)} on save = {grams(liveStockMg - liveCalc.totalStockDeductedMg)}</div>{/if}
      </div>
     {/if}

     <!-- Post-Melt Weight & Differences -->
     <div class="grid gap-3 rounded-lg border bg-zinc-50/70 p-3 sm:grid-cols-3">
      <label class="grid gap-1 text-xs font-medium">Post-melt weight ({unitLabel})
       <Input type="number" step="any" min="0" placeholder="After melting" value={mgToStr(draft.postMeltMg)} oninput={e => { if (draft) { draft.postMeltMg = strToMg(e.currentTarget.value); dirty = true; } }} disabled={!writable}/>
      </label>
      <label class="grid gap-1 text-xs font-medium">Actual assayed purity (%)
       <Input type="number" step="0.01" min="0" max="100" placeholder="Lab purity" value={bpsToStr(draft.actualTouchBps)} oninput={e => { if (draft) { draft.actualTouchBps = strToBps(e.currentTarget.value); dirty = true; } }} disabled={!writable}/>
      </label>
      <div class="grid content-center gap-0.5 text-xs">
       <span class="text-muted-foreground">Weight difference</span>
       <span class={['text-base font-semibold tabular-nums', liveCalc.weightDiffMg < 0 ? 'text-red-700' : liveCalc.weightDiffMg > 0 ? 'text-emerald-700' : '']}>{weighed ? `${signedGrams(liveCalc.weightDiffMg)} (${percent(liveCalc.lossPctBps)})` : '—'}</span>
      </div>
     </div>

     <!-- Not weighed after the melt yet: what it will likely weigh and lose, by the earlier meltings. -->
     {#if guess}
      <div class="flex items-start gap-2 rounded-lg border bg-zinc-50/70 p-3 text-xs">
       <TrendingDown class="mt-0.5 size-4 shrink-0"/>
       {#if guess.ready}
        <div class="grid min-w-0 flex-1 gap-2">
         <b class="text-sm">Predicted for this melting</b>
         <div class="grid grid-cols-2 gap-x-3 gap-y-2 sm:grid-cols-3">
          <div><div class="label">Weight after melting</div><div class="text-base font-semibold tabular-nums">{grams(liveCalc.totalInputMg + guess.usualMg)}</div></div>
          <div><div class="label">Difference</div><div class="text-base font-semibold tabular-nums">{signedGrams(guess.usualMg)}</div></div>
          <div><div class="label">Difference in percent</div><div class="text-base font-semibold tabular-nums">{share(guess.usualMg, liveCalc.totalInputMg)}</div></div>
         </div>
         <span>Most weigh between {grams(liveCalc.totalInputMg + guess.mostMg)} and {grams(liveCalc.totalInputMg + guess.leastMg)} after such a melt</span>
         <span class="text-muted-foreground">{guess.similar ? `Predicted from ${guess.count} meltings of about this weight` : `Predicted from ${guess.count} meltings of other weights, so less sure`}</span>
        </div>
       {:else}
        <div class="grid min-w-0 gap-0.5"><b class="text-sm">No prediction yet</b><span>It needs {enough} earlier meltings weighed before and after. There are {guess.count} now.</span></div>
       {/if}
      </div>
     {/if}

     <!-- Is the difference OK? The answer, what is usual at this weight, and the earlier meltings nearest in weight beside this one. -->
     {#if check}
      <div class={['grid gap-3 rounded-lg border p-3 text-xs', checkBox[check.state]]}>
       <div class="flex items-start gap-2">
        {#if check.state === 'ok'}<CheckCircle2 class="mt-0.5 size-4 shrink-0 text-emerald-700"/>{:else if check.state === 'few'}<Scale class="mt-0.5 size-4 shrink-0"/>{:else}<AlertTriangle class={['mt-0.5 size-4 shrink-0', checkText[check.state]]}/>{/if}
        <div class="grid min-w-0 gap-0.5">
         <b class={['text-sm', check.state === 'few' ? '' : checkText[check.state]]}>{check.state === 'ok' ? 'This difference is OK' : check.state === 'high' ? 'This difference is too big' : check.state === 'gain' ? 'The weight went up: check both weights' : 'Too few meltings of about this weight to say if this is OK'}</b>
         {#if check.state === 'few'}
          <span>It needs 3 others of about this weight, weighed before and after. There are {check.count} now.</span>
         {:else}
          {#if check.similar}{#if check.usualMg < 0}<span>Usual loss at this weight: {grams(-check.usualMg)} ({share(check.usualMg, liveCalc.totalInputMg)})</span>{:else}<span>Usually nothing is lost at this weight</span>{/if}{/if}
          {#if check.limitMg}<span>OK up to a loss of {grams(-check.limitMg)} ({share(check.limitMg, liveCalc.totalInputMg)})</span>{/if}
          {#if check.state === 'high'}<span class="font-semibold">Over that by {grams(check.limitMg - liveCalc.weightDiffMg)}</span>{/if}
          <span class="text-muted-foreground">{check.similar ? `Judged by ${check.count} meltings of about this weight` : `Judged by ${check.count} meltings of other weights`}</span>
         {/if}
        </div>
       </div>
       {#if check.near.length}
        <div class="overflow-x-auto rounded-md border bg-white">
         <Table.Root class="text-xs">
          <Table.Header><Table.Row><Table.Head>Batch</Table.Head><Table.Head class="text-right">Input weight</Table.Head><Table.Head class="text-right">Difference</Table.Head></Table.Row></Table.Header>
          <Table.Body>
           <Table.Row class="font-semibold"><Table.Cell>This batch</Table.Cell><Table.Cell class="text-right tabular-nums">{grams(liveCalc.totalInputMg)}</Table.Cell><Table.Cell class={['text-right tabular-nums', checkText[check.state]]}>{signedGrams(liveCalc.weightDiffMg)}<div>{percent(liveCalc.lossPctBps)}</div></Table.Cell></Table.Row>
           {#each check.near as x (x.id)}
            <Table.Row><Table.Cell class="max-w-28 sm:max-w-none"><div class="truncate" translate="no">{x.name || x.code}</div><div class="label">{dateLabel(x.date)}</div></Table.Cell><Table.Cell class="text-right tabular-nums">{grams(x.inputMg)}</Table.Cell><Table.Cell class="text-right tabular-nums">{signedGrams(x.diffMg)}<div class="label">{share(x.diffMg, x.inputMg)}</div></Table.Cell></Table.Row>
           {/each}
          </Table.Body>
         </Table.Root>
        </div>
       {/if}
      </div>
     {/if}

     <label class="grid gap-1 text-xs font-medium">Notes
      <Textarea rows={2} placeholder="Crucible note, assay remark…" bind:value={draft.notes} oninput={() => dirty = true} disabled={!writable}/>
     </label>
    </section>
   {/if}

   <!-- The Planning tab: products, dies and groups -->
   {#if activePart === 'plan'}
    <section class="grid content-start gap-4 rounded-xl border bg-white p-4">
     <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex items-center gap-2"><Layers class="size-4 text-zinc-700"/><h3 class="font-semibold">Products, dies and groups to make</h3></div>
      <div class="flex items-center gap-1.5">
       <span class="hidden text-[11px] text-muted-foreground sm:inline">{productsLoading ? 'Loading products…' : `${productChoices.length} products`}</span>
       <Button size="sm" variant="outline" onclick={() => suggestOpen = true}><Sparkles data-icon="inline-start"/>Suggest</Button>
       {#if writable}<Button size="sm" variant="outline" onclick={() => addPlanItem(draft?.groups[0]?.id ?? '')}><Plus data-icon="inline-start"/>Item</Button>{/if}
      </div>
     </div>

     <!-- Create Group Bar -->
     {#if writable}
      <form class="flex gap-2" onsubmit={e => { e.preventDefault(); addGroup(); }}>
       <Input placeholder="New group name (e.g. Ring Die 16, Chain Set)…" aria-label="New group name" bind:value={newGroupName}/>
       <Button type="submit" variant="outline"><FolderPlus data-icon="inline-start"/>Add group</Button>
      </form>
     {/if}

     <!-- Groups with their totals, then the items in no group; one snippet draws a line of either (planRow, below). Its product list hangs
          out of the box, so the box rounds its own heading and cuts nothing off. -->
     <div class="@container grid gap-3">
      {#each draft.groups as g (g.id)}
       {const tot = $derived(groupTotals.get(g.id) ?? { wt: 0, pcs: 0, count: 0 })}
       <div class="rounded-lg border">
        <div class="flex flex-wrap items-center gap-2 rounded-t-lg border-b bg-zinc-50 px-3 py-2">
         <Input class="max-w-72 min-w-40 flex-1 font-medium" aria-label="Group name" bind:value={g.name} oninput={() => dirty = true} disabled={!writable}/>
         <span class="rounded-full border bg-white px-2.5 py-1 text-sm font-semibold tabular-nums">{grams(tot.wt)}</span>
         <span class="label">{tot.count} item{tot.count === 1 ? '' : 's'}{tot.pcs ? ` · ${tot.pcs} pcs` : ''}</span>
         {#if writable}
          <div class="ml-auto flex items-center gap-1">
           <Button size="sm" variant="outline" onclick={() => addPlanItem(g.id)}><Plus data-icon="inline-start"/>Item</Button>
           <Button size="icon-sm" variant="ghost" onclick={() => removeGroup(g.id)} aria-label="Remove group"><Trash2/></Button>
          </div>
         {/if}
        </div>
        <div class="divide-y">
         {#each draft.planItems.filter(it => it.groupId === g.id) as it (it.id)}{@render planRow(it, false)}{/each}
         {#if !tot.count}<p class="label p-4 text-center text-sm">No items in this group yet.</p>{/if}
        </div>
       </div>
      {/each}

      <!-- Ungrouped Plan Items -->
      {#if ungrouped.length || !draft.groups.length}
       <div class="rounded-lg border">
        <div class="flex items-center justify-between rounded-t-lg border-b bg-zinc-50 px-3 py-2 text-sm font-medium">
         <span>{draft.groups.length ? 'Ungrouped items' : 'Plan items'}</span>
         <span class="font-semibold tabular-nums">{grams(ungrouped.reduce((s, x) => s + x.weightMg, 0))}</span>
        </div>
        <div class="divide-y">
         {#each ungrouped as it (it.id)}{@render planRow(it, true)}{/each}
         {#if !ungrouped.length}
          <p class="label p-5 text-center text-sm">Add products and dies here, or use Suggest mode to load frequent groups from past batches.</p>
         {/if}
        </div>
       </div>
      {/if}
     </div>

     <!-- Grand Total Footer -->
     <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border bg-zinc-950 px-4 py-3 text-white">
      <div class="flex items-center gap-2 text-sm"><Scale class="size-4"/><span>Total planned weight</span></div>
      <div class="text-right">
       <div class="text-lg font-semibold tabular-nums">{grams(liveCalc.planTotalMg)}</div>
       <div class="text-xs text-zinc-300">Target {percent(draft.targetTouchBps)}{liveCalc.planTotalPieces ? ` · ${liveCalc.planTotalPieces} pcs` : ''}</div>
      </div>
     </div>
    </section>
   {/if}
  </div>

  <datalist id="melt-products">
   {#each productChoices as p (`${p.id}:${p.name}`)}<option value={p.name}></option>{/each}
  </datalist>
  <datalist id="melt-dies">
   {#each sug?.dies ?? [] as d (d)}<option value={d}></option>{/each}
  </datalist>
 </div>
{:else if estimating}
 <PurityEstimate {store} bind:draft={estimate} {unit} {writable} back={() => estimating = false}/>
{:else if analysing}
 <MeltLosses weighed={sug?.weighed ?? []} metal={store.metal} back={() => analysing = false} open={id => void openBatch(id)}/>
{:else}
 <!-- Batches List View -->
 <div class="grid gap-4">
  <div class="flex flex-wrap items-center justify-between gap-3">
   <div>
    <h2 class="text-2xl font-semibold tracking-tight">Melting Process</h2>
    <p class="label text-sm">Track {store.metal.toLowerCase()} melting weight &amp; loss, plan dies and groups, and auto-deduct suggested fine from stock.</p>
   </div>
   <div class="flex flex-wrap items-center gap-2">
    <Button variant="outline" size="icon-sm" onclick={loadAll} aria-label="Refresh"><RefreshCw class={loading ? 'animate-spin' : ''}/></Button>
    <Button variant="outline" size="sm" disabled={!sug} onclick={() => { analysing = true; scrollTo({ top: 0 }); }}><TrendingDown data-icon="inline-start"/>Loss analysis</Button>
    <Button variant="outline" size="sm" onclick={() => { estimating = true; scrollTo({ top: 0 }); }}><Calculator data-icon="inline-start"/>Purity estimator</Button>
    {#if writable}<Button size="sm" onclick={startNewBatch}><Plus data-icon="inline-start"/>New batch</Button>{/if}
   </div>
  </div>

  <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
   <div class="rounded-xl border bg-white p-3.5">
    <div class="label text-xs">Active batches</div>
    <div class="mt-1 text-2xl font-semibold tabular-nums">{totals?.active ?? '—'}</div>
   </div>
   <div class="rounded-xl border bg-white p-3.5">
    <div class="label text-xs">{store.metal} fine in stock</div>
    <div class="mt-1 text-2xl font-semibold tabular-nums">{grams(liveStockMg)}</div>
   </div>
   <div class="rounded-xl border bg-white p-3.5">
    <div class="label text-xs">Fine used from stock</div>
    <div class="mt-1 text-2xl font-semibold tabular-nums">{totals ? grams(totals.totalFineUsedMg) : '—'}</div>
   </div>
   <div class="rounded-xl border bg-white p-3.5">
    <div class="label text-xs">Total melting loss</div>
    <div class="mt-1 text-2xl font-semibold tabular-nums text-red-700">{totals ? grams(totals.totalLossMg) : '—'}</div>
    {#if totals?.weighedMg}<div class="label text-xs">{share(totals.totalLossMg, totals.weighedMg)} of {grams(totals.weighedMg)} melted</div>{/if}
   </div>
  </div>

  <Tabs.Root value={statusFilter || 'all'} onValueChange={v => { statusFilter = v === 'all' ? '' : v; void loadList(); }}>
   <Tabs.List variant="line" class="no-scrollbar h-auto w-full justify-start gap-1 overflow-x-auto overflow-y-hidden border-b bg-transparent p-0" aria-label="Batches by status">
    {#each tabs as [v, name] (v)}<Tabs.Trigger value={v} class="flex-none px-3 py-2">{name}{#if counts}<span class="rounded-full bg-muted px-1.5 text-xs tabular-nums">{counts[v]}</span>{/if}</Tabs.Trigger>{/each}
   </Tabs.List>
  </Tabs.Root>

  <div class="flex flex-wrap items-center gap-2">
   <div class="relative min-w-48 flex-1 max-w-sm">
    <Search class="text-muted-foreground pointer-events-none absolute top-2.5 left-2.5 size-4"/>
    <Input class="pl-8" placeholder="Search batch, product or die…" bind:value={search} oninput={searched}/>
   </div>
  </div>

  {#if loadErr}<p class="rounded-lg border border-red-200 bg-red-50 px-3 py-2 text-sm text-red-700">{loadErr}</p>{/if}

  <!-- A phone has no room for eight columns: there each batch is a card. -->
  <div class="hidden overflow-x-auto rounded-xl border bg-white md:block">
   <Table.Root>
    <Table.Header>
     <Table.Row>
      <Table.Head>Batch</Table.Head>
      <Table.Head>Date</Table.Head>
      <Table.Head>Status</Table.Head>
      <Table.Head class="text-right">Target Purity</Table.Head>
      <Table.Head class="text-right">Input Wt</Table.Head>
      <Table.Head class="text-right">Plan Total</Table.Head>
      <Table.Head class="text-right">Fine Needed</Table.Head>
      <Table.Head class="text-right">Diff / Loss</Table.Head>
     </Table.Row>
    </Table.Header>
    <Table.Body>
     {#each batches as b (b.id)}
      <Table.Row class="cursor-pointer hover:bg-muted/50" onclick={() => void openBatch(b.id)}>
       <Table.Cell>
        <div class="font-medium">{b.code}{b.name ? ` · ${b.name}` : ''}</div>
        <div class="label text-xs">{b.groups.length} groups · {b.planItems.length} plan items</div>
       </Table.Cell>
       <Table.Cell class="whitespace-nowrap text-sm">{dateLabel(b.date)}</Table.Cell>
       <Table.Cell><span class={['rounded-full px-2 py-0.5 text-xs font-medium', statusClass[b.status]]}>{statusLabels[b.status]}</span></Table.Cell>
       <Table.Cell class="text-right font-medium tabular-nums">{percent(b.targetTouchBps)}</Table.Cell>
       <Table.Cell class="text-right tabular-nums">{grams(b.calc.totalInputMg)}</Table.Cell>
       <Table.Cell class="text-right tabular-nums">{grams(b.calc.planTotalMg)}</Table.Cell>
       <Table.Cell class="text-right tabular-nums">{(b.calc.suggestion.fineNeededMg || b.calc.suggestion.minFineForTouchMg) > 0 ? grams(b.calc.suggestion.fineNeededMg || b.calc.suggestion.minFineForTouchMg) : '—'}</Table.Cell>
       <Table.Cell class={['text-right tabular-nums font-medium', b.calc.weightDiffMg < 0 ? 'text-red-700' : b.calc.weightDiffMg > 0 ? 'text-emerald-700' : '']}>{@render difference(b)}</Table.Cell>
      </Table.Row>
     {/each}
     {#if !batches.length && !loading}
      <Table.Row><Table.Cell colspan={8} class="label py-12 text-center">{@render none()}</Table.Cell></Table.Row>
     {/if}
    </Table.Body>
   </Table.Root>
  </div>
  <div class="divide-y rounded-xl border bg-white md:hidden">
   {#each batches as b (b.id)}
    <button type="button" class="grid w-full grid-cols-[minmax(0,1fr)_auto] gap-3 px-3.5 py-3 text-left" onclick={() => void openBatch(b.id)}>
     <span class="grid min-w-0 content-start gap-1">
      <span class="truncate font-medium">{b.code}{b.name ? ` · ${b.name}` : ''}</span>
      <span class="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs"><span class={['rounded-full px-2 py-0.5 font-medium', statusClass[b.status]]}>{statusLabels[b.status]}</span><span class="label">{dateLabel(b.date)}</span></span>
     </span>
     <span class="grid content-start gap-0.5 text-right text-sm tabular-nums"><span>{grams(b.calc.totalInputMg)} · {percent(b.targetTouchBps)}</span><span class={['font-medium', b.calc.weightDiffMg < 0 ? 'text-red-700' : b.calc.weightDiffMg > 0 ? 'text-emerald-700' : '']}>{@render difference(b)}</span></span>
    </button>
   {/each}
   {#if !batches.length && !loading}<p class="label py-12 text-center text-sm">{@render none()}</p>{/if}
  </div>
  {#if batches.length}
   <div class="flex flex-wrap items-center justify-center gap-3">
    <span class="label text-sm tabular-nums">Showing {batches.length} of {counts?.[statusFilter as keyof Counts || 'all'] ?? batches.length}</span>
    {#if next}<Button variant="outline" size="sm" disabled={loading} onclick={() => void loadList(next)}>Show more</Button>{/if}
   </div>
  {/if}
 </div>
{/if}

{#snippet none()}{#if statusFilter || search.trim()}No batch matches.{:else}No melting batches for {store.metal} yet. Click <b>New batch</b> to start.{/if}{/snippet}

<!-- What a listed batch lost, in grams and percent, and whether that is like the others; before it is weighed, what is predicted. -->
{#snippet difference(b: MeltBatch)}
 {const ck = $derived(checks.get(b.id))}
 {const g = $derived(guesses.get(b.id))}
 {#if b.postMeltMg > 0 && b.calc.totalInputMg > 0}{signedGrams(b.calc.weightDiffMg)}{#if ck}<span class={['block text-xs', checkText[ck.state]]}><span>{percent(b.calc.lossPctBps)}</span>{#if ck.state !== 'few'}{' · '}<span>{checkLabels[ck.state]}</span>{/if}</span>{/if}
 {:else if g}<span class="text-muted-foreground font-normal">≈ {signedGrams(g.usualMg)}<span class="block text-xs">Predicted {share(g.usualMg, b.calc.totalInputMg)}</span></span>
 {:else}—{/if}
{/snippet}

<!-- One planned item: product (with its picker), die, weight and pieces. loose: it is in no group, so it can be moved to one. -->
{#snippet planRow(it: MeltPlanItem, loose: boolean)}
 {const td = $derived(topDiesFor(it.productName))}
 {const pHits = $derived(writable && openPickerId === it.id ? matchingProducts(it.productName) : [])}
 <div class="grid grid-cols-2 gap-x-2 gap-y-2.5 p-3 @2xl:grid-cols-[minmax(0,1.4fr)_minmax(0,1fr)_8.5rem_6rem_2.25rem]">
  <div class="relative col-span-2 grid content-start gap-1 @2xl:col-span-1">
   <Input placeholder="Search or type product…" aria-label="Product" value={it.productName} onfocus={() => { if (writable) openPickerId = it.id; }} onblur={() => { setTimeout(() => { if (openPickerId === it.id) openPickerId = ''; }, 150); }} oninput={e => { onProductChange(it, e.currentTarget.value); openPickerId = it.id; }} disabled={!writable}/>
   {#if pHits.length}
    <div class="absolute top-11 left-0 z-30 max-h-60 w-full min-w-64 overflow-y-auto rounded-md border bg-white p-1 shadow-lg">
     {#each pHits as p (`${p.id}:${p.name}`)}
      <button type="button" class="flex w-full items-center justify-between gap-2 rounded px-2 py-2 text-left text-sm hover:bg-muted" onmousedown={e => { e.preventDefault(); pickProduct(it, p); }}>
       <span class="min-w-0 truncate font-medium">{p.name}{#if p.code} <span class="font-normal text-muted-foreground">· {p.code}</span>{/if}</span>
       <span class="shrink-0 text-xs text-muted-foreground tabular-nums">{p.purity ? `${p.purity} ` : ''}{p.stockMg ? grams(p.stockMg) : ''}</span>
      </button>
     {/each}
    </div>
   {/if}
   {#if loose && draft?.groups.length && writable}
    <NativeSelect class="w-full" aria-label="Group" value={it.groupId || ''} onchange={e => { it.groupId = e.currentTarget.value; dirty = true; }}>
     <option value="">No group</option>
     {#each draft.groups as g (g.id)}<option value={g.id}>Move to: {g.name}</option>{/each}
    </NativeSelect>
   {/if}
  </div>
  <div class="col-span-2 grid content-start gap-1.5 @2xl:col-span-1">
   <Input list="melt-dies" placeholder="Die / size" aria-label="Die or size" bind:value={it.dieName} oninput={() => dirty = true} disabled={!writable}/>
   {#if td.length && writable}
    <div class="flex flex-wrap gap-1">
     {#each td.slice(0, 3) as d (d.dieName)}
      <button type="button" class="rounded bg-zinc-100 px-2 py-1 text-xs text-zinc-700 hover:bg-zinc-200" onclick={() => { it.dieName = d.dieName; if (!it.weightMg && d.avgWeightMg) it.weightMg = d.avgWeightMg; dirty = true; }} title={`Used ${d.count}× with ${it.productName}`}>{d.dieName} ({d.count}×)</button>
     {/each}
    </div>
   {/if}
  </div>
  <label class="grid content-start gap-1 text-xs font-medium"><span class="@2xl:sr-only">Weight ({unitLabel})</span>
   <Input class="text-right font-medium tabular-nums" type="number" step="any" min="0" inputmode="decimal" placeholder={`Wt (${unitLabel})`} value={mgToStr(it.weightMg)} oninput={e => { it.weightMg = strToMg(e.currentTarget.value); dirty = true; }} disabled={!writable}/>
  </label>
  <div class="flex items-end gap-1 @2xl:contents">
   <label class="grid min-w-0 flex-1 content-start gap-1 text-xs font-medium"><span class="@2xl:sr-only">Pieces</span>
    <Input class="text-right font-medium tabular-nums" type="number" min="0" inputmode="numeric" placeholder="Pcs" value={it.pieces || ''} oninput={e => { it.pieces = Math.max(0, Math.round(Number(e.currentTarget.value) || 0)); dirty = true; }} disabled={!writable}/>
   </label>
   {#if writable}<Button variant="ghost" size="icon" onclick={() => removePlanItem(it.id)} aria-label="Remove item"><Trash2/></Button>{/if}
  </div>
 </div>
{/snippet}

<!-- Suggest Mode Dialog (from previous melting history) -->
<Dialog.Root bind:open={suggestOpen}>
 <Dialog.Content class="max-h-[85dvh] max-w-2xl overflow-y-auto">
  <Dialog.Header>
   <Dialog.Title class="flex items-center gap-2"><Sparkles class="size-4"/>Group &amp; Die Suggest Mode</Dialog.Title>
   <Dialog.Description>Learned from {sug?.batchesAnalyzed ?? 0} previous {store.metal.toLowerCase()} melting batches.</Dialog.Description>
  </Dialog.Header>
  <Input placeholder="Filter products, dies or groups…" bind:value={suggestFilter}/>
  <div class="grid gap-4 py-2">
   <div class="grid gap-2">
    <h4 class="text-sm font-semibold">Suggested groups</h4>
    {#each filteredSugGroups.slice(0, 12) as sg (`${sg.source}:${sg.name}`)}
     <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border p-3">
      <div class="min-w-0 flex-1">
       <div class="flex items-center gap-2 font-medium text-sm">
        <span class="truncate">{sg.name}</span>
        <span class="rounded bg-zinc-100 px-1.5 py-0.5 text-[10px] text-zinc-700">{sg.count}× used</span>
       </div>
       <div class="label mt-0.5 text-xs">
        {sg.items.slice(0, 4).map(i => `${i.productName || '—'} · ${i.dieName || '—'}`).join(', ')}{sg.items.length > 4 ? '…' : ''} · Avg {grams(sg.totalAvgWeightMg)}
       </div>
      </div>
      {#if writable && draft}<Button size="sm" variant="outline" onclick={() => applySuggestedGroup(sg)}>Apply group</Button>{/if}
     </div>
    {/each}
    {#if !filteredSugGroups.length}<p class="label text-xs">No saved group history yet — create groups in batches and they will appear here automatically.</p>{/if}
   </div>

   <div class="grid gap-2">
    <h4 class="text-sm font-semibold">Most-used dies by product</h4>
    {#each filteredProdDies.slice(0, 15) as pd (pd.productName)}
     <div class="rounded-lg border p-3">
      <div class="flex items-center justify-between text-sm font-medium">
       <span>{pd.productName}</span>
       <span class="label text-xs">{pd.totalUses}× total</span>
      </div>
      <div class="mt-2 flex flex-wrap gap-1.5">
       {#each pd.dies.slice(0, 6) as d (d.dieName)}
        <button type="button" class="rounded-full border px-2.5 py-1 text-xs hover:bg-muted" onclick={() => applyProductDie(pd, d)}>
         <b>{d.dieName}</b> · {d.count}× · avg {grams(d.avgWeightMg)}
        </button>
       {/each}
      </div>
     </div>
    {/each}
    {#if !filteredProdDies.length}<p class="label text-xs">Add products and dies to batches to build die recommendations.</p>{/if}
   </div>
  </div>
 </Dialog.Content>
</Dialog.Root>

<!-- Delete Confirmation -->
<Dialog.Root open={!!deleteTarget} onOpenChange={v => { if (!v) deleteTarget = null; }}>
 <Dialog.Content class="max-w-sm">
  <Dialog.Header>
   <Dialog.Title>Delete {deleteTarget?.code}?</Dialog.Title>
   <Dialog.Description>
    {#if (deleteTarget?.calc?.totalStockDeductedMg ?? 0) > 0}
     This will return <b>{grams(deleteTarget!.calc.totalStockDeductedMg)}</b> of deducted fine back to {store.metal} metal stock.
    {:else}
     This melting batch will be removed from your active list.
    {/if}
   </Dialog.Description>
  </Dialog.Header>
  <Dialog.Footer>
   <Button variant="outline" onclick={() => deleteTarget = null}>Cancel</Button>
   <Button variant="destructive" disabled={saving} onclick={confirmDelete}>Delete batch</Button>
  </Dialog.Footer>
 </Dialog.Content>
</Dialog.Root>
