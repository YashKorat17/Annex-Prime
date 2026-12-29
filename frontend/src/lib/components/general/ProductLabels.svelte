<script lang="ts">
 import { onDestroy, onMount, untrack } from 'svelte';
 import { qrUrl } from '$lib/codes';
 import { Barcode, Box, Check, FileDown, ImagePlus, LayoutTemplate, PackagePlus, Pencil, Plus, Printer, QrCode, RotateCcw, Scale, Tag, Trash2, X, Zap } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Badge } from '$lib/components/ui/badge';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import * as Table from '$lib/components/ui/table';
 import Combobox from './Combobox.svelte';
 import ScaleBar from './ScaleBar.svelte';
 import { api, type Reply } from '$lib/api';
 import { scale } from '$lib/scale.svelte';
 import { instantLayoutLabel, instantOff, instantPrint, printInBrowser } from '$lib/printroute';
 import { downloadBarcode, downloadQr, getLabelSize, labelPresets, marginFor, printRackSheets, setLabelSize } from '$lib/labels';
 import { labelCode, newLabelTag } from '$lib/scan';
 import { layoutLabelsPDF, layoutSvg, type LabelLayout, type LabelVars } from '$lib/layoutlabel';
 import { beep } from '$lib/tone';
 import { titleWords } from '$lib/validate';
 import { bagWeight, blankRecord, canWrite, hasFeature, isImitation, matchWeightRange, mgPer, percent, piecesOf, qtyLabel, rangeTypeLabels, rangeTypeOf, settingsOf, unitOf, toUnit, fromUnit, unitStep, grams, weightRangeText, type DeviceInput, type ERPRecord, type LabelBatch, type ProductLabel, type ProductLabelSummary, type RackQty, type RangeType, type WeightRange, type WeightUnit } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import type { ProductLabelSpec } from '$lib/pdf';
 import { downloading, savePDF, withPDF } from '$lib/waiting.svelte';
 // Generate Barcode: QR labels for products, optionally stored into a Box/Rack, with automatic Weight Range matching.
 //  - Store in Box: select an existing Rack/Box or create one inline, enter/read Rack/Box weight, and print/download Box/Rack labels.
 //  - With weight: gross comes from the scale (or typed / F9), less bag weight = net weight; automatically matches any product Weight Range.
 //  - Without weight: code, name and QR code (touch and size if chosen), as many copies as asked.
 //  - Weight Group Barcodes: download or print barcodes for each configured weight range (Weight -> Sizes or Size -> Weights).
 let { product, store, touchAt = 0 }: { product: ERPRecord; store: WorkspaceStore; touchAt?: number } = $props();
 type Mode = 'weight' | 'plain';
 type Precision = 0 | 1 | 2 | 3;
 type PrintState = 'no' | 'busy' | 'yes' | 'failed';
 type Row = { key: string; labelId?: string; productId: string; name: string; code: string; metal: string; touchBps: number; grossMg: number; bagMg: number; netMg: number; precision: Precision; size: string; copies: number; mode: Mode; tag: string; rangeId?: string; rangeLabel?: string; printed: PrintState; stocked: boolean; boxed: boolean; rackId?: string };

 // One person's in one company: the rack, the layout and the picture on the label are that company's own.
 const prefsKey = `annexprime-label-maker:${untrack(() => `${store.company.id}:${store.user?.id ?? ''}`)}`;
 type Prefs = { mode: Mode; bag: number; precision: Precision; steadySec: number; auto: boolean; autoPrint: boolean; autoStock: boolean; autoRack: boolean; storeInBox: boolean; rackId: string; symbolText: string; symbolImage: string; showTouch: boolean; showSize: boolean; layoutId: string };
 const loadPrefs = (): Prefs => {
  const base: Prefs = { mode: 'weight', bag: 0, precision: 2, steadySec: 1, auto: false, autoPrint: false, autoStock: false, autoRack: false, storeInBox: false, rackId: '', symbolText: '', symbolImage: '', showTouch: true, showSize: true, layoutId: '' };
  try {
   const raw = JSON.parse(localStorage.getItem(prefsKey) || '{}');
   const mode: Mode = raw.mode === 'plain' ? 'plain' : 'weight';
   const precision: Precision = raw.precision === 0 || raw.precision === 1 || raw.precision === 2 || raw.precision === 3 ? raw.precision : 2;
   const steadySec = typeof raw.steadySec === 'number' && raw.steadySec >= 0.5 && raw.steadySec <= 10 ? raw.steadySec : 1;
   return { ...base, ...raw, mode, precision, steadySec };
  } catch { return base; }
 };
 let prefs = $state<Prefs>(loadPrefs());
 $effect(() => { const p = $state.snapshot(prefs); try { localStorage.setItem(prefsKey, JSON.stringify(p)); } catch { /* no storage, or the image is too big for it */ } });

 let products = $derived(store.records.filter(r => r.kind === 'products'));
 let productId = $state(untrack(() => product.id));
 $effect(() => { if (product.id && productId !== product.id) productId = product.id; });
 let picked = $derived(products.find(p => p.id === productId) ?? product);
 let settings = $derived(settingsOf(store.company));
 let imit = $derived(isImitation(settings, picked.metal));
 let wUnit = $derived(unitOf(settings, picked.metal));
 let prec = $derived<Precision>(prefs.precision === 0 || prefs.precision === 1 || prefs.precision === 2 || prefs.precision === 3 ? prefs.precision : 2);
 const stepFor = (dec: Precision) => Number((1 / 10 ** dec).toFixed(dec));
 const roundPrecMg = (mg: number, u: WeightUnit, dec: Precision) => {
  const step = Math.round(mgPer(u) / 10 ** dec);
  return step <= 1 ? mg : Math.round(mg / step) * step;
 };
 const fmtPrec = (mg: number, u: WeightUnit, dec: Precision) => `${(roundPrecMg(mg, u, dec) / mgPer(u)).toFixed(dec)} ${u}`;
 let options = $derived(products.map(p => ({ value: p.id, label: `${p.name} · ${p.metal}`, hint: `${p.code}${p.stocks.length ? ' · ' + p.stocks.map(s => s.touchBps ? percent(s.touchBps) : '').filter(Boolean).join(', ') : ''}`, text: `${p.name} ${p.code} ${p.qrCode}`, exact: [p.qrCode, p.code].filter(Boolean) })));

 // Store in Box / Rack selection and inline creation.
 let racks = $derived(store.records.filter(r => r.kind === 'racks' && r.metal === picked.metal));
 let rackOptions = $derived(racks.map(r => ({ value: r.id, label: `${r.name}${r.box ? ' · Box' : ''}`, hint: [r.group, r.code, qtyLabel(r.weightMg, piecesOf(r.rackItems))].filter(Boolean).join(' · '), text: `${r.name} ${r.code} ${r.qrCode} ${r.group}`, exact: [r.qrCode, r.code].filter(Boolean) })));
 let selectedRack = $derived(racks.find(r => r.id === prefs.rackId));
 let canRack = $derived(!!store.user && canWrite(store.user.role, 'racks'));
 let boxWeight = $state<number | undefined>();
 let boxWeightFocused = $state(false);
 $effect(() => {
  const r = selectedRack;
  untrack(() => { boxWeight = r?.boxWeightMg ? Number((r.boxWeightMg / mgPer(wUnit)).toFixed(prec)) : undefined; });
 });
 let boxWeightMg = $derived(roundPrecMg(fromUnit(boxWeight, wUnit), wUnit, prec));
 let createRackOpen = $state(false);
 let newRackName = $state('');
 let newRackGroup = $state('');
 let newRackBox = $state(true);
 let newRackQty = $state<RackQty>('weight');
 let createRackBusy = $state(false);
 $effect(() => { if (createRackOpen) untrack(() => { newRackQty = imit ? 'both' : 'weight'; }); });
 async function createRack() {
  const name = titleWords(newRackName);
  if (name.length < 2) { toast.error('Enter a rack or box name of at least 2 characters'); return; }
  createRackBusy = true;
  try {
   const rec = { ...blankRecord('racks'), name, group: titleWords(newRackGroup), metal: picked.metal, box: newRackBox, rackQty: newRackQty, ...(boxWeightMg > 0 ? { boxWeightMg } : {}) };
   const res = await store.create('racks', rec);
   prefs.rackId = res.data.id;
   prefs.storeInBox = true;
   newRackName = ''; newRackGroup = ''; createRackOpen = false;
   toast.success(`${newRackBox ? 'Box' : 'Rack'} ${res.data.name} created`);
  } catch (e) { toast.error((e as Error).message); } finally { createRackBusy = false; }
 }
 async function saveBoxWeightToRack() {
  if (!selectedRack || !canRack) return;
  if ((selectedRack.boxWeightMg ?? 0) === boxWeightMg) return;
  try {
   await store.update({ ...selectedRack, boxWeightMg, keepStock: true });
  } catch (e) { toast.error((e as Error).message || 'Could not update box weight'); }
 }

 // Touch: one the product holds stock at, or typed; none on an imitation metal.
 let touches = $derived(imit ? [] : [...new Set(picked.stocks.map(s => s.touchBps).filter(Boolean))].sort((a, b) => b - a));
 let touch = $state<number | undefined>();
 let pickedId = $derived(picked.id);
 $effect(() => { void pickedId; untrack(() => { const at = !imit && touchAt && pickedId === product.id ? touchAt : touches[0]; touch = at ? at / 100 : undefined; if (at && at === touchAt) prefs.showTouch = true; if (prefs.rackId && !racks.some(r => r.id === prefs.rackId)) prefs.rackId = ''; resetSteady(); }); });
 let gross = $state<number | undefined>();
 let bagFocused = $state(false);
 let size = $state('');
 let copies = $state(1);
 let touchBps = $derived(imit ? 0 : Math.round((touch || 0) * 100));
 let grossMg = $derived(roundPrecMg(fromUnit(gross, wUnit), wUnit, prec));
 let bagMg = $derived(roundPrecMg(fromUnit(prefs.bag || undefined, wUnit), wUnit, prec));
 let netMg = $derived(roundPrecMg(Math.max(0, grossMg - bagMg), wUnit, prec));

 // Weight ranges: two types — Weight -> Sizes, or Size -> Weights.
 let productRangeType = $derived<RangeType>(rangeTypeOf(picked));
 let productRanges = $derived(picked.weightRanges ?? []);
 let refreshTimer: ReturnType<typeof setTimeout> | null = null;
 function scheduleRefresh() {
  if (refreshTimer) clearTimeout(refreshTimer);
  refreshTimer = setTimeout(() => { refreshTimer = null; void store.refresh(); }, 1500);
 }
 let labelSummary = $state<ProductLabelSummary>({ productId: '', total: { pieces: 0, netMg: 0 }, ranges: {} });
 function refreshSummary() {
  if (!picked.id) return;
  api<{ data: ProductLabelSummary }>(`/labels/summary?productId=${encodeURIComponent(picked.id)}`).then(res => {
   labelSummary = res.data ?? { productId: picked.id, total: { pieces: 0, netMg: 0 }, ranges: {} };
  }).catch(() => { labelSummary = { productId: picked.id, total: { pieces: 0, netMg: 0 }, ranges: {} }; });
 }
 $effect(() => { void pickedId; refreshSummary(); });

 // Batches: one touch can hold many batches; view all barcodes of a batch, update/delete labels inside a batch, mark finished/not finished, print/PDF, or delete a batch.
 let batches = $state<LabelBatch[]>([]);
 let batchesBusy = $state(false);
 let batchFilterTouch = $state<'current' | 'all'>('current');
 let batchCreateOpen = $state(false);
 let batchName = $state('');
 let batchNotFinished = $state(false);
 let batchTargetId = $state('');
 let batchSaving = $state(false);
 let activeBatch = $state<LabelBatch | null>(null);
 let activeBatchLabels = $state<ProductLabel[]>([]);
 let activeBatchOpen = $state(false);
 let activeBatchBusy = $state(false);
 let editBatchName = $state('');
 let editBatchNotFinished = $state(false);
 let batchUpdating = $state(false);
 let selectedBatchLabelIds = $state<string[]>([]);
 let editBatchLabelId = $state('');
 let editLblGross = $state<number | undefined>();
 let editLblBag = $state<number | undefined>();
 let editLblSize = $state('');
 let editLblTouch = $state<number | undefined>();
 let editLblBusy = $state(false);
 function loadBatches() {
  if (!picked.id) { batches = []; return; }
  batchesBusy = true;
  api<Reply<LabelBatch[]>>(`/labels/batches?productId=${encodeURIComponent(picked.id)}`).then(res => {
   batches = res.data ?? [];
  }).catch(() => { batches = []; }).finally(() => { batchesBusy = false; });
 }
 $effect(() => { void pickedId; loadBatches(); });
 let visibleBatches = $derived(batchFilterTouch === 'all' || imit || !touchBps ? batches : batches.filter(b => b.touchBps === touchBps));
 async function createBatch() {
  if (!picked.id || !batchEligibleRows.length || batchSaving) return;
  if (!batchTargetId && !imit && !touchBps) { toast.error('Pick or type a purity for this batch'); return; }
  batchSaving = true;
  try {
   const labelsPayload = batchEligibleRows.map(r => ({
    tag: r.tag,
    touchBps: imit ? 0 : r.touchBps,
    grossMg: r.grossMg,
    bagMg: r.bagMg,
    netMg: r.netMg,
    size: r.size,
   }));
   let res: Reply<{ batch: LabelBatch; labels: ProductLabel[] }>;
   if (batchTargetId) {
    res = await api<Reply<{ batch: LabelBatch; labels: ProductLabel[] }>>(`/labels/batches/${encodeURIComponent(batchTargetId)}/labels`, 'POST', { labels: labelsPayload });
   } else {
    res = await api<Reply<{ batch: LabelBatch; labels: ProductLabel[] }>>('/labels/batches', 'POST', {
     productId: picked.id,
     touchBps: imit ? 0 : touchBps,
     name: batchName.trim(),
     rackId: prefs.storeInBox && selectedRack ? selectedRack.id : '',
     notFinished: batchNotFinished,
     labels: labelsPayload,
    });
   }
   const savedLabels = res.data?.labels ?? [];
   for (const lbl of savedLabels) {
    const target = rows.find(x => x.tag === lbl.tag);
    if (target) target.labelId = lbl.id;
   }
   batchName = '';
   batchNotFinished = false;
   batchTargetId = '';
   batchCreateOpen = false;
   loadBatches();
   refreshSummary();
   toast.success(res.message || 'Batch saved');
  } catch (e) { toast.error((e as Error).message || 'Could not save batch'); } finally { batchSaving = false; }
 }
 async function openBatch(b: LabelBatch) {
  activeBatch = b;
  editBatchName = b.name;
  editBatchNotFinished = !!b.notFinished;
  activeBatchLabels = [];
  selectedBatchLabelIds = [];
  editBatchLabelId = '';
  activeBatchOpen = true;
  activeBatchBusy = true;
  try {
   const res = await api<Reply<{ batch: LabelBatch; labels: ProductLabel[] }>>(`/labels/batches/${encodeURIComponent(b.id)}`);
   activeBatch = res.data?.batch ?? b;
   editBatchName = activeBatch.name;
   editBatchNotFinished = !!activeBatch.notFinished;
   activeBatchLabels = res.data?.labels ?? [];
  } catch (e) {
   toast.error((e as Error).message || 'Could not load batch barcodes');
  } finally { activeBatchBusy = false; }
 }
 async function updateBatchDetails() {
  if (!activeBatch || batchUpdating) return;
  const cleanName = editBatchName.trim();
  if (!cleanName) { toast.error('Enter a batch name'); return; }
  batchUpdating = true;
  try {
   const res = await api<Reply<LabelBatch>>(`/labels/batches/${encodeURIComponent(activeBatch.id)}`, 'PATCH', {
    name: cleanName,
    notFinished: editBatchNotFinished,
   });
   const updated = res.data ?? { ...activeBatch, name: cleanName, notFinished: editBatchNotFinished };
   activeBatch = updated;
   batches = batches.map(x => x.id === updated.id ? { ...x, name: updated.name, notFinished: updated.notFinished } : x);
   toast.success('Batch updated');
  } catch (e) { toast.error((e as Error).message || 'Could not update batch'); } finally { batchUpdating = false; }
 }
 async function addTableRowsToActiveBatch() {
  if (!activeBatch || !batchEligibleRows.length || batchSaving) return;
  batchSaving = true;
  try {
   const res = await api<Reply<{ batch: LabelBatch; labels: ProductLabel[] }>>(`/labels/batches/${encodeURIComponent(activeBatch.id)}/labels`, 'POST', {
    labels: batchEligibleRows.map(r => ({
     tag: r.tag, touchBps: imit ? 0 : r.touchBps, grossMg: r.grossMg, bagMg: r.bagMg, netMg: r.netMg, size: r.size,
    })),
   });
   for (const lbl of res.data?.labels ?? []) {
    const target = rows.find(x => x.tag === lbl.tag);
    if (target) target.labelId = lbl.id;
   }
   toast.success(res.message || 'Labels added to batch');
   await openBatch(res.data?.batch ?? activeBatch);
   loadBatches();
   refreshSummary();
  } catch (e) { toast.error((e as Error).message || 'Could not add labels to batch'); } finally { batchSaving = false; }
 }
 function startEditBatchLabel(lbl: ProductLabel) {
  editBatchLabelId = lbl.id;
  const g = lbl.grossMg || lbl.netMg;
  editLblGross = Number((g / mgPer(wUnit)).toFixed(prec));
  editLblBag = lbl.bagMg ? Number((lbl.bagMg / mgPer(wUnit)).toFixed(prec)) : 0;
  editLblSize = lbl.size ?? '';
  editLblTouch = lbl.touchBps ? lbl.touchBps / 100 : undefined;
 }
 async function saveBatchLabel(lbl: ProductLabel) {
  if (editLblBusy) return;
  const grossMgVal = roundPrecMg(fromUnit(editLblGross, wUnit), wUnit, prec);
  const bagMgVal = roundPrecMg(fromUnit(editLblBag, wUnit), wUnit, prec);
  const netMgVal = Math.max(0, grossMgVal - bagMgVal);
  if (netMgVal <= 0) { toast.error('Net weight must be greater than zero'); return; }
  const touchVal = imit ? 0 : Math.round((editLblTouch || 0) * 100);
  if (touchVal < 0 || touchVal > 10000) { toast.error('Purity must be 0–100%'); return; }
  editLblBusy = true;
  try {
   const res = await api<Reply<ProductLabel>>(`/labels/${encodeURIComponent(lbl.id)}`, 'PATCH', {
    grossMg: grossMgVal, bagMg: bagMgVal, netMg: netMgVal, size: editLblSize.trim(), touchBps: touchVal,
   });
   const updated = res.data;
   const delta = updated.netMg - lbl.netMg;
   activeBatchLabels = activeBatchLabels.map(x => x.id === lbl.id ? updated : x);
   if (activeBatch) {
    activeBatch = { ...activeBatch, totalNetMg: Math.max(0, activeBatch.totalNetMg + delta) };
    batches = batches.map(x => x.id === activeBatch!.id ? { ...x, totalNetMg: activeBatch!.totalNetMg } : x);
   }
   editBatchLabelId = '';
   refreshSummary();
   toast.success('Label updated');
  } catch (e) { toast.error((e as Error).message || 'Could not update label'); } finally { editLblBusy = false; }
 }
 async function deleteBatchLabels(ids: string[]) {
  if (!ids.length || !picked.id) return;
  try {
   const res = await api<{ message: string }>('/labels/remove', 'POST', { productId: picked.id, ids });
   const idSet = new Set(ids);
   const removedNet = activeBatchLabels.filter(x => idSet.has(x.id)).reduce((s, x) => s + x.netMg, 0);
   activeBatchLabels = activeBatchLabels.filter(x => !idSet.has(x.id));
   selectedBatchLabelIds = selectedBatchLabelIds.filter(id => !idSet.has(id));
   for (const r of rows) if (r.labelId && idSet.has(r.labelId)) r.labelId = undefined;
   if (activeBatch) {
    activeBatch = { ...activeBatch, labelCount: activeBatchLabels.length, totalNetMg: Math.max(0, activeBatch.totalNetMg - removedNet) };
    batches = batches.map(x => x.id === activeBatch!.id ? { ...x, labelCount: activeBatch!.labelCount, totalNetMg: activeBatch!.totalNetMg } : x);
   }
   refreshSummary();
   toast.success(res.message || 'Deleted selected labels');
  } catch (e) { toast.error((e as Error).message || 'Could not delete labels'); }
 }
 async function deleteBatch(b: LabelBatch) {
  try {
   await api(`/labels/batches/${encodeURIComponent(b.id)}`, 'DELETE');
   batches = batches.filter(x => x.id !== b.id);
   if (activeBatch?.id === b.id) { activeBatchOpen = false; activeBatch = null; }
   refreshSummary();
   toast.success(`Batch ${b.name} deleted`);
  } catch (e) { toast.error((e as Error).message || 'Could not delete batch'); }
 }
 function batchLabelsToRows(list: ProductLabel[]): Row[] {
  return list.map(lbl => {
   const wr = matchWeightRange(picked, lbl.netMg, lbl.size ?? '');
   return {
    key: lbl.id, labelId: lbl.id, productId: picked.id, name: picked.name, code: picked.qrCode || picked.code,
    metal: picked.metal, touchBps: lbl.touchBps ?? 0, grossMg: lbl.grossMg || lbl.netMg, bagMg: lbl.bagMg ?? 0,
    netMg: lbl.netMg, precision: prec, size: lbl.size ?? '', copies: 1, mode: 'weight', tag: lbl.tag,
    rangeId: wr?.id, rangeLabel: rangeLabelFor(wr), printed: 'no', stocked: false, boxed: false
   };
  });
 }

 let wrOpen = $state(false);
 let wrType = $state<RangeType>('weight_to_sizes');
 let wrName = $state('');
 let wrMin = $state<number | undefined>();
 let wrMax = $state<number | undefined>();
 let wrSizesText = $state('');
 let wrSize = $state('');
 let wrItems = $state<{ name: string; min: number | undefined; max: number | undefined }[]>([{ name: '', min: undefined, max: undefined }]);
 let wrBusy = $state(false);
 $effect(() => { void pickedId; untrack(() => { wrType = productRangeType; }); });
 async function saveRangeType(nextType: RangeType) {
  wrType = nextType;
  if (!picked.id || !canStock || nextType === productRangeType) return;
  wrBusy = true;
  try {
   const res = await api<Reply<{ rangeType?: RangeType; weightRanges?: WeightRange[] }>>('/labels/weight-range', 'POST', { productId: picked.id, rangeType: nextType });
   picked.rangeType = res.data?.rangeType ?? nextType;
   picked.weightRanges = res.data?.weightRanges ?? picked.weightRanges;
   void store.refresh();
   refreshSummary();
   toast.success(`Range type set to ${rangeTypeLabels[nextType]}`);
  } catch (e) { toast.error((e as Error).message); } finally { wrBusy = false; }
 }
 async function saveWeightRange() {
  if (!picked.id || wrBusy) return;
  if (wrType === 'size_to_weights') {
   const cleanSize = wrSize.trim();
   if (!cleanSize) { toast.error('Enter a size first (e.g. 18 in, 7)'); return; }
   const items = wrItems.filter(x => x.name.trim() || x.min !== undefined || x.max !== undefined).map(x => ({
    id: '', name: x.name.trim(), size: cleanSize, minMg: fromUnit(x.min, wUnit), maxMg: fromUnit(x.max, wUnit)
   }));
   if (!items.length) { toast.error('Add at least one weight or weight range for this size'); return; }
   if (items.some(x => x.maxMg > 0 && x.maxMg < x.minMg)) { toast.error('Max weight must be at least min weight'); return; }
   wrBusy = true;
   try {
    const res = await api<Reply<{ rangeType?: RangeType; weightRanges?: WeightRange[] }>>('/labels/weight-range', 'POST', { productId: picked.id, rangeType: 'size_to_weights', items });
    picked.rangeType = res.data?.rangeType ?? 'size_to_weights';
    picked.weightRanges = res.data?.weightRanges ?? [];
    wrSize = ''; wrItems = [{ name: '', min: undefined, max: undefined }]; wrOpen = false;
    void store.refresh();
    refreshSummary();
    toast.success('Size & weight ranges added');
   } catch (e) { toast.error((e as Error).message); } finally { wrBusy = false; }
   return;
  }
  const minMg = fromUnit(wrMin, wUnit), maxMg = fromUnit(wrMax, wUnit);
  const sizes = wrSizesText.split(',').map(s => s.trim()).filter(Boolean);
  if (maxMg > 0 && maxMg < minMg) { toast.error('Max weight must be at least min weight'); return; }
  if (!wrName.trim() && minMg === 0 && maxMg === 0 && !sizes.length) { toast.error('Enter a range name, weight or sizes'); return; }
  wrBusy = true;
  try {
   const res = await api<Reply<{ rangeType?: RangeType; weightRanges?: WeightRange[] }>>('/labels/weight-range', 'POST', { productId: picked.id, rangeType: 'weight_to_sizes', name: wrName.trim(), minMg, maxMg, sizes });
   picked.rangeType = res.data?.rangeType ?? 'weight_to_sizes';
   picked.weightRanges = res.data?.weightRanges ?? [];
   wrName = ''; wrMin = undefined; wrMax = undefined; wrSizesText = ''; wrOpen = false;
   void store.refresh();
   refreshSummary();
   toast.success('Weight range added to product');
  } catch (e) { toast.error((e as Error).message); } finally { wrBusy = false; }
 }
 async function deleteWeightRange(rid: string) {
  if (!picked.id || wrBusy) return;
  wrBusy = true;
  try {
   const res = await api<Reply<{ rangeType?: RangeType; weightRanges?: WeightRange[] }>>(`/labels/weight-range/${encodeURIComponent(rid)}?productId=${encodeURIComponent(picked.id)}`, 'DELETE');
   picked.weightRanges = res.data?.weightRanges ?? [];
   void store.refresh();
   refreshSummary();
   toast.success('Weight range removed');
  } catch (e) { toast.error((e as Error).message); } finally { wrBusy = false; }
 }

 // Automatically match a weight range when in With weight mode, and surface quick-pick sizes from the range config.
 let matchedDraftRange = $derived(prefs.mode === 'weight' && netMg > 0 ? matchWeightRange(picked, netMg, size) : undefined);
 let hasWeightRanges = $derived(prefs.mode === 'weight' && productRanges.length > 0 && netMg > 0);
 let rangeWeightMatches = $derived(hasWeightRanges ? productRanges.filter(wr => netMg >= wr.minMg && (wr.maxMg === 0 || netMg <= wr.maxMg)) : []);
 let rangeMissingSize = $derived(hasWeightRanges && !matchedDraftRange && productRangeType === 'size_to_weights' && !size.trim() && rangeWeightMatches.length > 1);
 let outOfWeightRange = $derived(hasWeightRanges && !matchedDraftRange && !rangeMissingSize);
 let quickSizes = $derived.by(() => {
  if (productRangeType === 'size_to_weights') return [...new Set(productRanges.map(r => r.size?.trim() ?? '').filter(Boolean))];
  if (matchedDraftRange?.sizes?.length) return matchedDraftRange.sizes;
  return [...new Set(productRanges.flatMap(r => r.sizes ?? []).map(s => s.trim()).filter(Boolean))];
 });
 const rangeLabelFor = (wr?: WeightRange) => wr ? weightRangeText(wr, productRangeType) : '';

 const w = (mg: number, u: WeightUnit = wUnit, dec: Precision = prec) => fmtPrec(mg, u, dec);
 const code = (r: Pick<Row, 'code' | 'touchBps' | 'grossMg' | 'bagMg' | 'netMg' | 'mode' | 'tag' | 'rangeId'>) => labelCode(r.code, {
  touchBps: r.mode === 'plain' && !prefs.showTouch ? 0 : r.touchBps,
  grossMg: r.mode === 'weight' ? r.grossMg : 0,
  bagMg: r.mode === 'weight' ? r.bagMg : 0,
  weightMg: r.mode === 'weight' ? r.netMg : 0,
  tag: r.mode === 'weight' ? r.tag : '',
  rangeId: r.mode === 'plain' && r.rangeId ? r.rangeId : ''
 });
 function linesOf(r: Row): string[] {
  const u = unitOf(settings, r.metal), d = r.precision ?? prec;
  const out = [r.code];
  if (r.touchBps && (r.mode === 'weight' || prefs.showTouch)) out.push(`Purity ${percent(r.touchBps)}`);
  if (r.mode === 'weight') { out.push(`G ${w(r.grossMg, u, d)}${r.bagMg ? ` · Bag ${w(r.bagMg, u, d)}` : ''}`); out.push(`Net ${w(r.netMg, u, d)}`); }
  if (r.rangeLabel) out.push(`Range ${r.rangeLabel}`);
  if (r.size && (r.mode === 'weight' || prefs.showSize)) out.push(`Size ${r.size}`);
  return out;
 }
 const specOf = (r: Row): ProductLabelSpec => ({ qr: code(r), name: r.name, lines: linesOf(r), copies: r.copies, symbol: prefs.symbolImage ? { image: prefs.symbolImage } : prefs.symbolText.trim() ? { text: prefs.symbolText.trim() } : undefined });

 let nextTag = $state(newLabelTag());
 let draft = $derived<Row>({ key: 'draft', productId: picked.id, name: picked.name, code: picked.qrCode || picked.code, metal: picked.metal, touchBps, grossMg, bagMg, netMg, precision: prec, size: size.trim(), copies: prefs.mode === 'weight' ? 1 : Math.max(1, Math.round(copies || 1)), mode: prefs.mode, tag: nextTag, rangeId: matchedDraftRange?.id, rangeLabel: rangeLabelFor(matchedDraftRange), printed: 'no', stocked: false, boxed: false });
 let problem = $derived(!picked.id ? 'Pick a product' : !imit && draft.mode === 'weight' && !touchBps ? 'Pick or type a purity' : touchBps > 10000 ? 'A purity is up to 100%' : draft.mode === 'weight' && netMg <= 0 ? 'The net weight must be more than zero' : rangeMissingSize ? 'Pick a size to match one of this product’s weight ranges' : outOfWeightRange ? `Net weight (${w(netMg)}) is outside this product’s weight ranges — create a new product or add a weight range` : '');

 // Layouts: show ALL non-hidden layouts (product & non-preset first, then all other layouts).
 let layouts = $state<LabelLayout[]>([]);
 $effect(() => {
  void store.changes.printing;
  if (!open || !hasFeature('printing')) return;
  api<Reply<LabelLayout[]>>('/printing/layouts').then(r => {
   layouts = (r.data ?? []).filter(l => !l.hidden).sort((a, b) => Number(a.type !== 'product') - Number(b.type !== 'product') || Number(!!a.preset) - Number(!!b.preset));
  }).catch(() => layouts = []);
 });
 let layout = $derived(layouts.find(l => l.id === prefs.layoutId));
 const gramsAt = (mg: number, dec: Precision = prec) => mg ? (roundPrecMg(mg, 'g', dec) / 1000).toFixed(dec) : '';
 function varsOf(r: Row): LabelVars {
  const p = products.find(x => x.id === r.productId), c = store.company, d = r.precision ?? prec;
  return { companyName: c.name, companyPhone: c.phone ?? '', companyCity: c.city ?? '', companyGstin: c.gstin ?? '', name: r.name, code: p?.code ?? r.code, qrCode: code(r), group: p?.group ?? '', category: p?.category ?? '', metal: r.metal, purity: p?.purity ?? '', hsn: p?.hsn ?? '',
   touch: r.touchBps && (r.mode !== 'plain' || prefs.showTouch) ? (r.touchBps / 100).toFixed(2) : '', grossWeight: r.mode === 'weight' ? gramsAt(r.grossMg, d) : '', lessWeight: r.mode === 'weight' ? gramsAt(r.bagMg, d) : '', netWeight: r.mode === 'weight' ? gramsAt(r.netMg, d) : '',
   pieces: r.mode === 'weight' ? '1' : String(r.copies || 1), size: r.size && (r.mode !== 'plain' || prefs.showSize) ? r.size : '', mark: prefs.symbolText.trim(), wastage: p?.saleWastageBps ? (p.saleWastageBps / 100).toFixed(2) : '' };
 }
 const jobData = (r: Row) => { const v = varsOf(r); return { qrCode: v.qrCode, touch: v.touch, grossWeight: v.grossWeight, lessWeight: v.lessWeight, netWeight: v.netWeight, pieces: v.pieces, size: v.size, mark: v.mark }; };

 let preview = $state('');
 let layoutPreview = $state('');
 $effect(() => { preview = qrUrl(code(draft)); });
 $effect(() => { const l = layout, v = varsOf(draft); if (!l) { layoutPreview = ''; return; } void layoutSvg(l, v).then(s => layoutPreview = s).catch(() => layoutPreview = ''); });

 let rows = $state<Row[]>([]);
 let selectedKeys = $state<string[]>([]);
 let batchEligibleRows = $derived(rows.filter(r => r.mode === 'weight' && r.netMg > 0 && r.productId === picked.id && (imit || r.touchBps === touchBps)));
 let showRangeCol = $derived(productRanges.length > 0 || rows.some(r => !!r.rangeLabel));
 let label = $state(getLabelSize('product'));
 function setSize(name: string) { const p = labelPresets.find(x => x.name === name); if (!p) return; label = { w: p.w, h: p.h, m: marginFor(p.w, p.h) }; setLabelSize('product', label); }
 let presetName = $derived(layout ? `${layout.widthMm} × ${layout.heightMm || 25} mm` : labelPresets.find(p => p.w === label.w && p.h === label.h)?.name ?? `${label.w} × ${label.h} mm`);

 let instantReason = $derived(instantOff(store.printingDevices));
 let busy = $state(false);
 async function build(list: Row[]) {
  if (layout) return layoutLabelsPDF(layout, list.map(r => ({ vars: varsOf(r), copies: r.copies })));
  const { buildProductLabelsPDF } = await import('$lib/pdf'); return buildProductLabelsPDF(list.map(specOf), label);
 }
 const mark = (list: Row[], state: PrintState) => { for (const r of list) { const row = rows.find(x => x.key === r.key); if (row) row.printed = state; } };
 async function instant(list: Row[], quiet = false) {
  if (!list.length) return;
  mark(list, 'busy');
  try {
   let msg = '';
   if (layout) { const msgs = await Promise.all(list.map(async r => { const m = await instantLayoutLabel(store.company, r.productId, layout.id, jobData(r), r.copies, `Label · ${r.name}${r.tag ? ` · ${r.tag}` : ''}`); mark([r], 'yes'); return m; })); msg = msgs[msgs.length - 1] ?? ''; }
   else { msg = await instantPrint(store.company, product, () => build(list), list.length === 1 ? `Label · ${list[0].name}` : `${list.reduce((n, r) => n + r.copies, 0)} labels`, 1); mark(list, 'yes'); }
   if (!quiet) toast.success(list.length > 1 && layout ? `${list.length} labels sent to the printer` : msg);
  } catch (e) { mark(list.filter(r => rows.find(x => x.key === r.key)?.printed === 'busy'), 'failed'); toast.error((e as Error).message || 'Could not send the labels to the printer'); }
 }
 async function run(what: 'print' | 'pdf' | 'instant', list = rows) {
  if (!list.length) { toast.error('Add a label to the table first'); return; }
  busy = true;
  try { if (what === 'instant') await instant(list); else await downloading(`labels-${what}`, async () => { const { document, filename } = await build(list); if (what === 'pdf') savePDF(document, filename); else { printInBrowser(document, filename); mark(list, 'yes'); } }, 'PDF'); }
  catch (e) { toast.error((e as Error).message); } finally { busy = false; }
 }

 // Weight Group wise Barcode print / download helpers.
 const groupRowFor = (wr: WeightRange): Row => ({
  key: `group-${wr.id}`, productId: picked.id, name: picked.name, code: picked.qrCode || picked.code, metal: picked.metal,
  touchBps: !imit && prefs.showTouch ? touchBps : 0, grossMg: 0, bagMg: 0, netMg: 0, precision: prec,
  size: wr.size || (wr.sizes?.length ? wr.sizes.join(', ') : ''), copies: 1, mode: 'plain', tag: '', rangeId: wr.id,
  rangeLabel: weightRangeText(wr, productRangeType), printed: 'no', stocked: false, boxed: false
 });
 async function runGroup(what: 'pdf' | 'print' | 'instant' | 'barcode' | 'qr', wrList: WeightRange[]) {
  if (!wrList.length) return;
  if (what === 'barcode' || what === 'qr') {
   const wr = wrList[0], r = groupRowFor(wr), payload = code(r), fileBase = `${r.code}-${wr.name || wr.size || wr.id}`;
   if (what === 'barcode') await downloadBarcode(picked, payload, fileBase); else await downloadQr(picked, payload, fileBase);
   return;
  }
  const list = wrList.map(groupRowFor);
  busy = true;
  try {
   if (what === 'instant') await instant(list);
   else await downloading(`group-${what}`, async () => { const { document, filename } = await build(list); if (what === 'pdf') savePDF(document, filename); else printInBrowser(document, filename); }, 'PDF');
  } catch (e) { toast.error((e as Error).message); } finally { busy = false; }
 }

 // Product-wise base label print / download (even before adding rows to the table).
 async function runBaseProduct(what: 'pdf' | 'print' | 'barcode' | 'qr') {
  if (what === 'barcode') { await downloadBarcode(picked); return; }
  if (what === 'qr') { await downloadQr(picked); return; }
  const row: Row = { ...draft, key: 'base', mode: 'plain', tag: '', rangeId: undefined, rangeLabel: undefined, copies: Math.max(1, Math.round(copies || 1)) };
  await run(what, [row]);
 }

 // Box / Rack label print / download: merges any unboxed table rows so the label shows the latest box contents.
 let tableNetMg = $derived(rows.filter(r => r.mode === 'weight').reduce((s, r) => s + r.netMg, 0));
 let unboxedNetMg = $derived(rows.filter(r => r.mode === 'weight' && !r.boxed).reduce((s, r) => s + r.netMg, 0));
 let rackSnapshot = $derived.by((): ERPRecord | undefined => {
  if (!selectedRack) return undefined;
  const items = selectedRack.rackItems.map(i => ({ ...i }));
  for (const r of rows) {
   if (r.boxed || r.metal !== selectedRack.metal) continue;
   const t = isImitation(settings, r.metal) ? 0 : r.touchBps;
   const wt = r.mode === 'weight' ? r.netMg : 0;
   const pcs = r.mode === 'weight' ? 1 : r.copies;
   if (!wt && !pcs) continue;
   const hit = items.find(i => i.productId === r.productId && i.touchBps === t);
   if (hit) { hit.weightMg += wt; hit.pieces = (hit.pieces ?? 0) + pcs; }
   else items.push({ productId: r.productId, productName: r.name, touchBps: t, weightMg: wt, pieces: pcs });
  }
  return { ...selectedRack, rackItems: items, weightMg: items.reduce((s, i) => s + i.weightMg, 0), boxWeightMg: boxWeightMg || selectedRack.boxWeightMg };
 });
 async function runRack(what: 'pdf' | 'print' | 'instant' | 'barcode' | 'qr') {
  const target = rackSnapshot;
  if (!target) { toast.error('Select or create a rack / box first'); return; }
  busy = true;
  try {
   if (boxWeightMg !== (selectedRack?.boxWeightMg ?? 0)) await saveBoxWeightToRack();
   if (what === 'barcode') await downloadBarcode(target);
   else if (what === 'qr') await downloadQr(target);
   else if (what === 'print') await printRackSheets([target], store.records, getLabelSize('rack'));
   else if (what === 'pdf') await withPDF(`pdf:${target.id}`, pdf => pdf.exportRackSheetsPDF([target], store.records, getLabelSize('rack')));
   else { const { instantPrintRecord } = await import('$lib/pdf'); toast.success(await instantPrintRecord(target, store.company, store.records, target.metal, getLabelSize('rack'))); }
  } catch (e) { toast.error((e as Error).message); } finally { busy = false; }
 }

 async function placeInRack(rack: ERPRecord, productRec: ERPRecord, touchBpsVal: number, weightMg: number, pieces: number, keepStock: boolean) {
  await api(`/records/racks/${rack.id}/stock`, 'POST', { productId: productRec.id, touchBps: touchBpsVal, weightMg, pieces, keepStock });
 }
 async function removeFromRack(rackId: string, productIdVal: string, touchBpsVal: number, weightMg: number, pieces: number, keepStock: boolean) {
  await api(`/records/racks/${rackId}/stock`, 'POST', { productId: productIdVal, touchBps: touchBpsVal, weightMg, pieces, keepStock, remove: true });
 }

 function add(auto = false) {
  if (problem) {
   if (!auto) toast.error(problem);
   else if (outOfWeightRange || rangeMissingSize) toast.error(problem, { id: 'range-mismatch' });
   return;
  }
  const row: Row = { ...draft, key: crypto.randomUUID(), tag: draft.mode === 'weight' ? nextTag : '', rangeId: draft.mode === 'weight' ? matchedDraftRange?.id : undefined, rangeLabel: draft.mode === 'weight' ? rangeLabelFor(matchedDraftRange) : undefined };
  rows.push(row);
  nextTag = newLabelTag();
  if (prefs.mode === 'weight' && live !== null && live > 0) armed = false;
  if (auto) beep();
  const wantStock = prefs.autoStock && canStock && picked.id;
  const wantRack = prefs.autoRack && prefs.storeInBox && selectedRack && canRack && selectedRack.metal === picked.metal;
  if (wantStock || wantRack) {
   const canAutoStock = row.mode === 'weight' && row.netMg > 0 && (imit || row.touchBps > 0);
   const canImitPlain = row.mode === 'plain' && imit && row.copies > 0;
   if (canAutoStock || canImitPlain) {
    const wt = row.mode === 'weight' ? row.netMg : 0;
    const pcs = imit ? (row.mode === 'weight' ? 1 : row.copies) : 0;
    const tb = imit ? 0 : row.touchBps;
    if (wantRack && selectedRack) {
     const targetRack = selectedRack;
     void placeInRack(targetRack, picked, tb, wt, pcs, !wantStock).then(() => {
      const target = rows.find(x => x.key === row.key);
      if (target) { target.stocked = !!wantStock; target.boxed = true; target.rackId = targetRack.id; }
      scheduleRefresh();
     }).catch(e => toast.error((e as Error).message || (wantStock ? 'Could not add to rack & stock' : 'Could not add to rack')));
    } else if (wantStock) {
     void store.action(picked, 'stock', { delta: wt, pieces: pcs, touchBps: tb, reason: `Generate barcode: ${row.tag || row.name}` }).then(() => {
      const target = rows.find(x => x.key === row.key);
      if (target) target.stocked = true;
     }).catch(e => toast.error((e as Error).message || 'Could not add to stock'));
    }
   }
  }
  if (prefs.autoPrint) { if (instantReason) toast.error(`Not printed: Instant Print is off (${instantReason})`, { id: 'auto-print-off' }); else void instant([row], true); }
  if (prefs.mode !== 'weight') size = '';
 }
 async function reverseRow(row: Row, skipLabelDelete = false) {
  if (row.labelId && !skipLabelDelete) {
   void api(`/labels/${row.labelId}`, 'DELETE').then(() => refreshSummary()).catch(() => {});
  }
  const rowImit = isImitation(settings, row.metal);
  const wt = row.mode === 'weight' ? row.netMg : 0;
  const pcs = rowImit ? (row.mode === 'weight' ? 1 : row.copies) : 0;
  const tb = rowImit ? 0 : row.touchBps;
  if (wt <= 0 && pcs <= 0) return;
  try {
   if (row.boxed && row.rackId) {
    await removeFromRack(row.rackId, row.productId, tb, wt, pcs, !row.stocked);
    scheduleRefresh();
   } else if (row.stocked) {
    const p = products.find(x => x.id === row.productId);
    if (p) await store.action(p, 'stock', { delta: -wt, pieces: -pcs, touchBps: tb, reason: `Deleted generated label: ${row.tag || row.name}` });
   }
  } catch (e) {
   toast.error((e as Error).message || 'Could not remove deleted label from stock / rack');
  }
 }
 function remove(key: string) {
  const row = rows.find(r => r.key === key);
  rows = rows.filter(r => r.key !== key);
  selectedKeys = selectedKeys.filter(k => k !== key);
  if (row) void reverseRow(row);
 }
 async function removeSelected() {
  if (!selectedKeys.length) return;
  const sel = new Set(selectedKeys);
  const targets = rows.filter(r => sel.has(r.key));
  const labelIds = targets.map(r => r.labelId).filter((id): id is string => !!id);
  rows = rows.filter(r => !sel.has(r.key));
  selectedKeys = [];
  if (labelIds.length && picked.id) {
   try {
    await api('/labels/remove', 'POST', { productId: picked.id, ids: labelIds });
    refreshSummary();
    loadBatches();
   } catch (e) { toast.error((e as Error).message || 'Could not delete selected labels'); }
  }
  for (const r of targets) void reverseRow(r, true);
  toast.success(`Removed ${targets.length} label${targets.length === 1 ? '' : 's'}`);
 }
 async function clearRows() {
  const prev = rows;
  const labelIds = prev.map(r => r.labelId).filter((id): id is string => !!id);
  rows = [];
  selectedKeys = [];
  if (labelIds.length && picked.id) {
   try {
    await api('/labels/remove', 'POST', { productId: picked.id, ids: labelIds });
    refreshSummary();
    loadBatches();
   } catch { /* fall back individually if needed */ }
  }
  for (const r of prev) void reverseRow(r, true);
 }

 // The scale: shared stream, F9/F10 settings, auto-deduction, and ~1 second steady auto-add.
 let live = $derived(scale.deductedWeightMg());
 let follow = $state(true);
 let steadyTimer: ReturnType<typeof setTimeout> | null = null;
 let armed = $state(true);
 let steadyTarget = -1;
 function resetSteady() {
  if (steadyTimer) { clearTimeout(steadyTimer); steadyTimer = null; }
  armed = true;
  steadyTarget = -1;
 }
 function heard(d: DeviceInput) {
  if (prefs.mode !== 'weight') return;
  const raw = scale.rawWeightMg(d);
  if (raw === null) return;
  const mg = roundPrecMg(scale.applyDeduction(raw), wUnit, prec);
  if (follow) gross = Number((mg / mgPer(wUnit)).toFixed(prec));
  if (!armed && (raw <= 0 || mg <= 0)) armed = true;
  // Added by itself only from a scale: this computer's own port, or a computer whose port is open and online. A weight typed on
  // another page, or sent by anyone else, still fills the field, and a person adds it.
  if (!prefs.auto || !armed || mg <= bagMg || !scale.fromScale(d)) {
   if (steadyTimer) { clearTimeout(steadyTimer); steadyTimer = null; }
   steadyTarget = mg;
   return;
  }
  if (mg !== steadyTarget || !steadyTimer) {
   if (steadyTimer) clearTimeout(steadyTimer);
   steadyTarget = mg;
   const delayMs = Math.max(400, Math.min(10000, Math.round((prefs.steadySec || 1) * 1000)));
   steadyTimer = setTimeout(() => {
    steadyTimer = null;
    if (prefs.mode !== 'weight' || !prefs.auto || !armed) return;
    if (steadyTarget > bagMg) {
     armed = false;
     if (follow) gross = Number((steadyTarget / mgPer(wUnit)).toFixed(prec));
     add(true);
    }
   }, delayMs);
  }
 }
 $effect(() => {
  if (!hasFeature('printing')) { resetSteady(); return; }
  const release = scale.acquire(heard);
  return () => { release(); resetSteady(); };
 });
 onDestroy(() => { resetSteady(); if (refreshTimer) clearTimeout(refreshTimer); });
 onMount(() => {
  const onGlobalInstant = (e: Event) => {
   if (e.defaultPrevented) return;
   e.preventDefault();
   if (instantReason) { toast.error(`Instant Print is off: ${instantReason}`); return; }
   if (rows.length) void run('instant');
   else if (picked.id) void runBaseProduct('print');
  };
  const onGlobalPrint = (e: Event) => { if (e.defaultPrevented || !rows.length) return; e.preventDefault(); if (!busy) void run('print'); };
  window.addEventListener('annex:instant-print', onGlobalInstant);
  window.addEventListener('annex:print', onGlobalPrint);
  return () => { window.removeEventListener('annex:instant-print', onGlobalInstant); window.removeEventListener('annex:print', onGlobalPrint); };
 });

 function applyF9() {
  const r = scale.readF9();
  if (r.error) { toast.error(r.error); return; }
  if (r.field === 'pieces' || r.weightMg === undefined) { toast.error('Switch F9 setting (F10) to Weight or Unit weight for barcode weights'); return; }
  const val = Number((roundPrecMg(r.weightMg, wUnit, prec) / mgPer(wUnit)).toFixed(prec));
  if (boxWeightFocused) {
   boxWeight = val;
   toast.success(`Box weight ${val.toFixed(prec)} ${wUnit} loaded`, { duration: 1500 });
  } else if (prefs.mode !== 'weight') {
   toast.error('Switch to With weight or focus Box weight to load scale weight');
  } else if (bagFocused) {
   prefs.bag = val;
   toast.success(`Bag weight ${val.toFixed(prec)} ${wUnit} loaded`, { duration: 1500 });
  } else {
   follow = false;
   gross = val;
   toast.success(`Weight ${val.toFixed(prec)} ${wUnit} loaded`, { duration: 1500 });
  }
 }
 function onWinKey(e: KeyboardEvent) {
  if (e.key === 'F9' && hasFeature('printing')) {
   e.preventDefault();
   applyF9();
  }
 }

 async function pickImage(e: Event & { currentTarget: HTMLInputElement }) {
  const file = e.currentTarget.files?.[0]; e.currentTarget.value = '';
  if (!file) return;
  try {
   const bitmap = await createImageBitmap(file), k = Math.min(1, 96 / Math.max(bitmap.width, bitmap.height));
   const canvas = Object.assign(document.createElement('canvas'), { width: Math.max(1, Math.round(bitmap.width * k)), height: Math.max(1, Math.round(bitmap.height * k)) });
   const g = canvas.getContext('2d')!; g.fillStyle = '#fff'; g.fillRect(0, 0, canvas.width, canvas.height); g.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
   prefs.symbolImage = canvas.toDataURL('image/png'); prefs.symbolText = '';
  } catch { toast.error('That image could not be read. Pick a PNG or JPEG.'); }
 }
 function keys(e: KeyboardEvent) { if (e.key === 'Enter' && (e.target as HTMLElement).tagName === 'INPUT' && (e.target as HTMLElement).getAttribute('role') !== 'combobox') { e.preventDefault(); add(); } }
 let total = $derived(rows.reduce((n, r) => n + r.copies, 0));
 let printedCount = $derived(rows.filter(r => r.printed === 'yes').length);

 type StockRow = { productId: string; name: string; metal: string; imit: boolean; unit: WeightUnit; precision: Precision; touch: number | undefined; weight: number | undefined; pieces: number; labels: number; keys: string[]; allStocked: boolean };
 let stockOpen = $state(false);
 let stockRows = $state<StockRow[]>([]);
 let stocking = $state(false);
 let stockApplyStock = $state(true);
 let stockApplyRack = $state(false);
 let canStock = $derived(!!store.user && canWrite(store.user.role, 'products'));
 let unstockedOnly = $derived(rows.filter(r => !r.stocked));
 let unboxedOnly = $derived(prefs.storeInBox && selectedRack ? rows.filter(r => !r.boxed) : []);
 let unsavedLabels = $derived(rows.filter(r => r.mode === 'weight' && r.netMg > 0 && !r.labelId));
 let savingLabels = $state(false);
 async function addLabels() {
  if (!unsavedLabels.length || savingLabels) return;
  savingLabels = true;
  try {
   const byProd = new Map<string, Row[]>();
   for (const r of unsavedLabels) {
    const arr = byProd.get(r.productId) ?? [];
    arr.push(r);
    byProd.set(r.productId, arr);
   }
   let saved = 0;
   for (const [pid, list] of byProd) {
    const res = await api<Reply<ProductLabel[]>>('/labels/bulk', 'POST', {
     productId: pid,
     rackId: prefs.storeInBox && selectedRack ? selectedRack.id : '',
     labels: list.map(r => ({
      tag: r.tag, touchBps: r.touchBps, grossMg: r.grossMg, bagMg: r.bagMg, netMg: r.netMg, size: r.size,
     })),
    });
    for (const lbl of res.data ?? []) {
     const target = rows.find(x => x.tag === lbl.tag);
     if (target) { target.labelId = lbl.id; saved++; }
    }
   }
   refreshSummary();
   toast.success(saved === 1 ? 'Added 1 label to database' : `Added ${saved} labels to database`);
  } catch (e) { toast.error((e as Error).message || 'Could not save labels'); } finally { savingLabels = false; }
 }
 function openStock(target: 'stock' | 'rack' = 'stock') {
  stockApplyStock = target === 'stock';
  stockApplyRack = target === 'rack' && !!(prefs.storeInBox && selectedRack && canRack);
  const source = target === 'rack' ? unboxedOnly : unstockedOnly;
  const out: StockRow[] = [];
  for (const r of source) {
   const im = isImitation(settings, r.metal), unit = unitOf(settings, r.metal), touchBps = im ? 0 : r.touchBps, dec = r.precision ?? prec;
   let s = out.find(x => x.productId === r.productId && Math.round((x.touch || 0) * 100) === touchBps && x.allStocked === r.stocked);
   if (!s) { s = { productId: r.productId, name: r.name, metal: r.metal, imit: im, unit, precision: dec, touch: im ? undefined : touchBps ? touchBps / 100 : undefined, weight: 0, pieces: 0, labels: 0, keys: [], allStocked: r.stocked }; out.push(s); }
   const pcs = r.mode === 'weight' ? 1 : r.copies;
   s.weight = Number(((s.weight || 0) + (r.mode === 'weight' ? toUnit(r.netMg, unit) : 0)).toFixed(dec)); s.pieces += pcs; s.labels += r.copies; s.keys.push(r.key);
  }
  for (const s of out) if (!s.weight) s.weight = undefined;
  stockRows = out; stockOpen = true;
 }
 async function addStock() {
  if (!stockApplyStock && !stockApplyRack) { toast.error('Select Add to stock, Add to rack, or both'); return; }
  for (const s of stockRows) {
   if (!s.imit && (!s.touch || s.touch <= 0 || s.touch > 100)) { toast.error(`Enter the purity of ${s.name} (0.01–100%)`); return; }
   if (!s.imit && !(s.weight && s.weight > 0)) { toast.error(`Enter the weight of ${s.name} to add`); return; }
   if (s.imit && !(s.weight && s.weight > 0) && s.pieces < 1) { toast.error(`Enter the weight or pieces of ${s.name}`); return; }
  }
  stocking = true;
  let done = 0;
  try {
   if (stockApplyRack && prefs.storeInBox && selectedRack && boxWeightMg !== (selectedRack.boxWeightMg ?? 0)) {
    await saveBoxWeightToRack();
   }
   for (const s of stockRows) {
    const p = products.find(x => x.id === s.productId); if (!p) continue;
    const wt = fromUnit(s.weight, s.unit), tb = s.imit ? 0 : Math.round((s.touch || 0) * 100), pcs = s.imit ? s.pieces : 0;
    if (stockApplyRack && prefs.storeInBox && selectedRack && canRack && selectedRack.metal === p.metal) {
     const keepStock = !stockApplyStock || s.allStocked;
     await placeInRack(selectedRack, p, tb, wt, pcs, keepStock);
     for (const key of s.keys) { const row = rows.find(x => x.key === key); if (row) { if (!keepStock) row.stocked = true; row.boxed = true; row.rackId = selectedRack.id; } }
    } else if (stockApplyStock) {
     await store.action(p, 'stock', { delta: wt, pieces: pcs, touchBps: tb, reason: `Generate barcode: ${s.labels} label${s.labels === 1 ? '' : 's'}` });
     for (const key of s.keys) { const row = rows.find(x => x.key === key); if (row) row.stocked = true; }
    }
    done++;
   }
   if (stockApplyRack && prefs.storeInBox && selectedRack) scheduleRefresh();
   toast.success(
    stockApplyRack && selectedRack
     ? stockApplyStock ? `Added ${done} product${done === 1 ? '' : 's'} to stock & ${selectedRack.name}` : `Placed ${done} product${done === 1 ? '' : 's'} in ${selectedRack.name} (stock unchanged)`
     : done === 1 ? `Added to the stock of ${stockRows[0].name}` : `Added to the stock of ${done} products`
   );
   stockOpen = false;
  } catch (e) { toast.error((e as Error).message); } finally { stocking = false; }
 }
</script>

<svelte:window onkeydown={onWinKey} />

<div class="grid gap-5">
 <div class="flex flex-wrap items-start justify-between gap-2">
  <div>
   <h2 class="flex items-center gap-2 text-2xl font-semibold"><Tag class="size-5"/>Generate Barcode</h2>
   <p class="label mt-1">Store pieces in a Box / Rack, make product or weight-group barcodes, check them in the table, and print or download them. Press F9 for scale weight, or F10 for scale settings.</p>
  </div>
 </div>
 <!-- svelte-ignore a11y_no_static_element_interactions -->
 <div class="grid gap-4" onkeydown={keys}>

   <!-- 1. Store in Box (Rack: Select Rack or Create a Rack) & Rack / Box Weight -->
   <div class={['grid gap-3 rounded-md border p-3', prefs.storeInBox && 'border-sky-300 bg-sky-50/40']}>
    <div class="flex flex-wrap items-center justify-between gap-2">
     <label class="flex items-center gap-2 font-medium"><Checkbox bind:checked={prefs.storeInBox}/><Box class="size-4"/>Store in Box / Rack</label>
     {#if selectedRack && prefs.storeInBox}
      <div class="flex flex-wrap items-center gap-1.5">
       <Button type="button" size="sm" variant="outline" disabled={busy} onclick={() => runRack('pdf')}><FileDown data-icon="inline-start"/>Box/Rack PDF</Button>
       <Button type="button" size="sm" variant="outline" disabled={busy} onclick={() => runRack('print')}><Printer data-icon="inline-start"/>Print Box/Rack</Button>
       <Button type="button" size="sm" variant="outline" disabled={busy} onclick={() => runRack('barcode')}><Barcode data-icon="inline-start"/>Box Barcode</Button>
       {#if !instantReason}<Button type="button" size="sm" variant="outline" disabled={busy} onclick={() => runRack('instant')}><Zap data-icon="inline-start"/>Instant Box</Button>{/if}
      </div>
     {/if}
    </div>
    {#if prefs.storeInBox}
     <div class="grid gap-3 sm:grid-cols-[1fr_auto_12rem] sm:items-end">
      <div class="field">
       <span class="label">Rack / Box ({picked.metal})</span>
       <Combobox label="Rack or Box" placeholder="Select a rack or box…" options={rackOptions} bind:value={prefs.rackId}/>
      </div>
      {#if canRack}
       <Button type="button" size="sm" variant="outline" onclick={() => createRackOpen = !createRackOpen}><Plus data-icon="inline-start"/>{createRackOpen ? 'Cancel' : 'Create Rack'}</Button>
      {/if}
      <label class="field">
       <span class="label">Rack / Box weight ({wUnit})</span>
       <Input type="number" min="0" step={stepFor(prec)} placeholder="Empty box weight" bind:value={boxWeight} onfocus={() => (boxWeightFocused = true, bagFocused = false)} onblur={() => void saveBoxWeightToRack()}/>
      </label>
     </div>
     {#if selectedRack}
      <div class="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground tabular-nums">
       <span>Selected: <strong class="text-foreground">{selectedRack.name}</strong>{selectedRack.box ? ' (Box)' : ''}</span>
       <span>In rack/box: <strong class="text-foreground">{qtyLabel(selectedRack.weightMg, piecesOf(selectedRack.rackItems))}</strong></span>
       {#if unboxedNetMg > 0}<span>Pending in table: <strong class="text-foreground">+{w(unboxedNetMg)}</strong></span>{/if}
       {#if boxWeightMg > 0}<span>Box weight: <strong class="text-foreground">{w(boxWeightMg)}</strong></span>{/if}
       <span>Total box weight: <strong class="text-foreground">{w(selectedRack.weightMg + unboxedNetMg + boxWeightMg)}</strong></span>
      </div>
     {/if}
     {#if createRackOpen && canRack}
      <div class="grid gap-3 rounded-md border bg-white p-3 sm:grid-cols-[1fr_1fr_auto] sm:items-end">
       <label class="field"><span class="label">Rack / Box name *</span><Input maxlength={160} placeholder="e.g. Box 01" bind:value={newRackName}/></label>
       <label class="field"><span class="label">Group (optional)</span><Input maxlength={240} placeholder="e.g. Front Counter" bind:value={newRackGroup}/></label>
       <Button type="button" size="sm" disabled={createRackBusy} onclick={createRack}>{createRackBusy ? 'Creating…' : 'Save Rack'}</Button>
       <div class="flex flex-wrap items-center gap-4 sm:col-span-3">
        <label class="flex items-center gap-2 text-sm"><Checkbox bind:checked={newRackBox}/>This is a box (sold whole)</label>
        <div class="flex items-center gap-2 text-xs">
         <span class="label">Counts</span>
         <ToggleGroup.Root type="single" variant="outline" size="sm" value={newRackQty} onValueChange={v => { if (v) newRackQty = v as RackQty; }} aria-label="Rack counts">
          <ToggleGroup.Item value="weight" class="px-2">Weight</ToggleGroup.Item>
          <ToggleGroup.Item value="piece" class="px-2">Pieces</ToggleGroup.Item>
          <ToggleGroup.Item value="both" class="px-2">Both</ToggleGroup.Item>
         </ToggleGroup.Root>
        </div>
       </div>
      </div>
     {/if}
    {/if}
   </div>

   <!-- 2. Mode tabs (With weight / Without weight) & Precision -->
   <div class="flex flex-wrap items-center justify-between gap-2">
    <ToggleGroup.Root type="single" variant="outline" value={prefs.mode} onValueChange={v => { if (v) prefs.mode = v as Mode; }} class="flex-wrap justify-start" aria-label="What the label holds">
     <ToggleGroup.Item value="weight" class="px-3"><Scale/>With weight</ToggleGroup.Item>
     <ToggleGroup.Item value="plain" class="px-3"><Tag/>Without weight</ToggleGroup.Item>
    </ToggleGroup.Root>
    <div class="flex items-center gap-2 text-xs">
     <span class="label">Precision</span>
     <ToggleGroup.Root type="single" variant="outline" size="sm" value={String(prec)} onValueChange={v => { if (v !== '') prefs.precision = Number(v) as Precision; }} aria-label="Weight decimal precision">
      <ToggleGroup.Item value="0" class="px-2">0</ToggleGroup.Item>
      <ToggleGroup.Item value="1" class="px-2">1</ToggleGroup.Item>
      <ToggleGroup.Item value="2" class="px-2">2</ToggleGroup.Item>
      <ToggleGroup.Item value="3" class="px-2">3</ToggleGroup.Item>
     </ToggleGroup.Root>
    </div>
   </div>

   <div class="grid gap-4 lg:grid-cols-[1fr_17rem]">
    <div class="grid content-start gap-3">
     <div class="grid gap-3 sm:grid-cols-[1fr_10rem]">
      <div class="field"><span class="label">Product</span><Combobox label="Product" placeholder="Name, code or QR code" {options} bind:value={productId}/></div>
      {#if !imit}<label class="field"><span class="label">Purity (%)</span><Input type="number" min="0.01" max="100" step="0.01" list="label-touches" bind:value={touch}/><datalist id="label-touches">{#each touches as t (t)}<option value={t / 100}></option>{/each}</datalist></label>{/if}
     </div>
     {#if touches.length > 1}<div class="flex flex-wrap items-center gap-1.5"><span class="label">In stock at:</span>{#each touches as t (t)}<Button type="button" size="sm" variant={touchBps === t ? 'default' : 'outline'} class="h-7 tabular-nums" onclick={() => touch = t / 100}>{percent(t)}</Button>{/each}</div>{/if}

     {#if prefs.mode === 'weight'}
      <div class="grid gap-3 rounded-md border p-3">
       {#if hasFeature('printing')}
        <ScaleBar onF9={applyF9} unit={wUnit} allowPieces={false} compact />
       {:else}
        <div class="flex flex-wrap items-center gap-2">
         <Scale class="size-4"/><span class="font-medium">Scale</span>
         <span class="label">The scale reads through AnnexOne Desktop, which your plan leaves out. Type the weight.</span>
        </div>
       {/if}
       <div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
        <label class="field"><span class="label">Gross ({wUnit})</span><Input type="number" min="0" step={stepFor(prec)} bind:value={gross} onfocus={() => (bagFocused = false, boxWeightFocused = false)} oninput={() => follow = false}/></label>
        <label class="field"><span class="label">Bag ({wUnit})</span><Input type="number" min="0" step={stepFor(prec)} bind:value={prefs.bag} onfocus={() => (bagFocused = true, boxWeightFocused = false)}/></label>
        <div class="field"><span class="label">Net ({wUnit})</span><div class="flex h-9 items-center rounded-md bg-muted px-2.5 font-medium tabular-nums">{w(netMg)}</div></div>
       </div>
       {#if matchedDraftRange}
        <div class="flex flex-wrap items-center gap-2 text-xs">
         <Badge variant="outline" class="border-emerald-400 text-emerald-700">Auto-matched range: {rangeLabelFor(matchedDraftRange)}</Badge>
         <span class="label">{rangeTypeLabels[productRangeType]}</span>
        </div>
       {:else if rangeMissingSize}
        <div class="flex flex-wrap items-center gap-2 rounded border border-amber-300 bg-amber-50/70 px-2.5 py-1.5 text-xs text-amber-800">
         <span>Weight {w(netMg)} matches multiple sizes. Pick a size below to match its weight range.</span>
        </div>
       {:else if outOfWeightRange}
        <div class="flex flex-wrap items-center justify-between gap-2 rounded border border-amber-300 bg-amber-50/70 px-2.5 py-1.5 text-xs text-amber-900">
         <span>Net weight <strong>{w(netMg)}</strong> is outside <strong>{picked.name}</strong>’s weight ranges. Create a new product or add a weight range.</span>
         <div class="flex flex-wrap items-center gap-1.5">
          <Button size="sm" variant="outline" class="h-7 bg-white text-xs" href="/products/new"><Plus class="size-3.5"/>Create product</Button>
          {#if canStock}<Button type="button" size="sm" variant="outline" class="h-7 bg-white text-xs" onclick={() => wrOpen = true}>Add weight range</Button>{/if}
         </div>
        </div>
       {/if}
       <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
        <label class="flex items-center gap-2"><Checkbox bind:checked={follow}/>Gross follows the scale</label>
        <label class="flex items-center gap-2"><Checkbox bind:checked={prefs.auto}/>Add by itself when steady for</label>
        <Input type="number" min="0.5" max="10" step="0.5" class="h-8 w-16" aria-label="Steady seconds" bind:value={prefs.steadySec}/><span class="label -ml-2">sec</span>
        {#if prefs.auto}
         {#if armed}<Badge class="bg-emerald-600 text-white hover:bg-emerald-600">Generate</Badge>
         {:else}<Badge variant="outline" class="border-amber-400 text-amber-700">Wait for 0</Badge>{/if}
        {/if}
        {#if live !== null}<span class="label ml-auto tabular-nums">Live {w(live)}</span>{/if}
       </div>
      </div>
     {:else}
      <div class="flex flex-wrap items-end gap-x-4 gap-y-2">
       <label class="field w-28"><span class="label">Labels</span><Input type="number" min="1" max="500" step="1" bind:value={copies}/></label>
       {#if !imit}<label class="flex h-9 items-center gap-2"><Checkbox bind:checked={prefs.showTouch}/>Purity</label>{/if}
       <label class="flex h-9 items-center gap-2"><Checkbox bind:checked={prefs.showSize}/>Size</label>
      </div>
      <p class="label">The code, name and QR code{prefs.showTouch && !imit ? ', with the purity' : ''}; no weight, bags or net weight.</p>
     {/if}

     <!-- Range Type & Create Weight Range -->
     <div class="grid gap-2 rounded-md border p-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
       <div class="flex flex-wrap items-center gap-2">
        <span class="font-medium text-sm">Weight ranges</span>
        <Badge variant="secondary">{rangeTypeLabels[productRangeType]}</Badge>
        <span class="label text-xs">{productRangeType === 'weight_to_sizes' ? '1 weight range → multiple sizes' : '1 size → multiple weights / ranges'}</span>
       </div>
       {#if canStock}
        <Button type="button" size="sm" variant="outline" onclick={() => wrOpen = !wrOpen}><Plus data-icon="inline-start"/>{wrOpen ? 'Cancel' : 'Create weight range'}</Button>
       {/if}
      </div>

      {#if wrOpen && canStock}
       <div class="grid gap-3 rounded-md border bg-muted/30 p-3">
        <div class="flex flex-wrap items-center gap-2">
         <span class="label">Range type</span>
         <ToggleGroup.Root type="single" variant="outline" size="sm" value={wrType} onValueChange={v => { if (v) void saveRangeType(v as RangeType); }} aria-label="Range type">
          <ToggleGroup.Item value="weight_to_sizes" class="px-2.5">Weight → Sizes</ToggleGroup.Item>
          <ToggleGroup.Item value="size_to_weights" class="px-2.5">Size → Weights</ToggleGroup.Item>
         </ToggleGroup.Root>
        </div>
        {#if wrType === 'weight_to_sizes'}
         <div class="grid gap-2 sm:grid-cols-[1fr_6rem_6rem_1fr_auto] sm:items-end">
          <label class="field"><span class="label">Name (optional)</span><Input maxlength={80} placeholder="e.g. Light 5-10 g" bind:value={wrName}/></label>
          <label class="field"><span class="label">Min ({wUnit})</span><Input type="number" min="0" step={unitStep(wUnit)} placeholder="0" bind:value={wrMin}/></label>
          <label class="field"><span class="label">Max ({wUnit})</span><Input type="number" min="0" step={unitStep(wUnit)} placeholder="No limit" bind:value={wrMax}/></label>
          <label class="field"><span class="label">Sizes (comma separated)</span><Input maxlength={200} placeholder="e.g. 16 in, 18 in, 20 in" bind:value={wrSizesText}/></label>
          <Button type="button" size="sm" disabled={wrBusy} onclick={saveWeightRange}>{wrBusy ? 'Saving…' : 'Save'}</Button>
         </div>
        {:else}
         <div class="grid gap-2">
          <label class="field sm:max-w-48"><span class="label">Size *</span><Input maxlength={24} placeholder="e.g. 18 in or 7" bind:value={wrSize}/></label>
          {#each wrItems as item, idx (idx)}
           <div class="grid grid-cols-[1fr_6rem_6rem_auto] items-end gap-2">
            <label class="field"><span class="label">Label (optional)</span><Input maxlength={80} placeholder="e.g. 8 g or Heavy" bind:value={item.name}/></label>
            <label class="field"><span class="label">Min / Wt ({wUnit})</span><Input type="number" min="0" step={unitStep(wUnit)} placeholder="0" bind:value={item.min}/></label>
            <label class="field"><span class="label">Max ({wUnit})</span><Input type="number" min="0" step={unitStep(wUnit)} placeholder="∞ (or same)" bind:value={item.max}/></label>
            <Button type="button" variant="ghost" size="icon" disabled={wrItems.length === 1} aria-label="Remove weight row" onclick={() => wrItems.splice(idx, 1)}><Trash2/></Button>
           </div>
          {/each}
          <div class="flex flex-wrap items-center justify-between gap-2">
           <Button type="button" size="sm" variant="outline" onclick={() => wrItems.push({ name: '', min: undefined, max: undefined })}><Plus data-icon="inline-start"/>Add weight / range</Button>
           <Button type="button" size="sm" disabled={wrBusy} onclick={saveWeightRange}>{wrBusy ? 'Saving…' : 'Save size ranges'}</Button>
          </div>
         </div>
        {/if}
       </div>
      {/if}

      {#if productRanges.length}
       <div class="flex flex-wrap items-center justify-between gap-2 pt-1">
        <span class="label text-xs">Weight Group Barcodes ({productRanges.length}) · {labelSummary.total.pieces} saved pc{labelSummary.total.pieces === 1 ? '' : 's'}</span>
        <div class="flex flex-wrap gap-1.5">
         <Button type="button" size="sm" variant="outline" class="h-7 text-xs" disabled={busy} onclick={() => runGroup('pdf', productRanges)}><FileDown data-icon="inline-start"/>All Groups PDF</Button>
         <Button type="button" size="sm" variant="outline" class="h-7 text-xs" disabled={busy} onclick={() => runGroup('print', productRanges)}><Printer data-icon="inline-start"/>Print All Groups</Button>
        </div>
       </div>
       <div class="grid gap-1.5 max-h-40 overflow-y-auto">
        {#each productRanges as wr (wr.id)}
         {const cnt = $derived(labelSummary.ranges?.[wr.id])}
         <div class="flex flex-wrap items-center justify-between gap-2 rounded border bg-white px-2.5 py-1.5 text-xs">
          <div class="min-w-0">
           <span class="font-medium">{weightRangeText(wr, productRangeType)}</span>
           <span class="label ml-1.5 tabular-nums">{cnt?.pieces ?? 0} pc{(cnt?.pieces ?? 0) === 1 ? '' : 's'}{cnt?.netMg ? ` · ${grams(cnt.netMg)}` : ''}</span>
          </div>
          <div class="flex flex-wrap items-center gap-1">
           <Button type="button" size="sm" variant="ghost" class="h-6 px-2 text-xs" disabled={busy} onclick={() => runGroup('pdf', [wr])} title="Download Weight Group PDF"><FileDown class="size-3.5"/>PDF</Button>
           <Button type="button" size="sm" variant="ghost" class="h-6 px-2 text-xs" disabled={busy} onclick={() => runGroup('barcode', [wr])} title="Download Weight Group Barcode PNG"><Barcode class="size-3.5"/>Barcode</Button>
           <Button type="button" size="sm" variant="ghost" class="h-6 px-2 text-xs" disabled={busy} onclick={() => runGroup('print', [wr])} title="Print Weight Group Label"><Printer class="size-3.5"/>Print</Button>
           {#if !instantReason}<Button type="button" size="sm" variant="ghost" class="h-6 px-2 text-xs" disabled={busy} onclick={() => runGroup('instant', [wr])} title="Instant Print Weight Group"><Zap class="size-3.5"/></Button>{/if}
           {#if canStock}<Button type="button" size="icon" variant="ghost" class="size-6" disabled={wrBusy} onclick={() => deleteWeightRange(wr.id)} aria-label="Delete weight range"><Trash2 class="size-3"/></Button>{/if}
          </div>
         </div>
        {/each}
       </div>
      {:else}
       <p class="label text-xs">No weight ranges yet for this product. Create one above to auto-group pieces and print weight group barcodes.</p>
      {/if}
     </div>

     <div class="grid gap-3 sm:grid-cols-[10rem_1fr]">
      <div class="field">
       <label class="field"><span class="label">Size (optional)</span><Input maxlength={24} placeholder="18 in, 7" bind:value={size}/></label>
       {#if quickSizes.length}
        <div class="mt-1 flex flex-wrap gap-1">
         {#each quickSizes as qs (qs)}<Button type="button" size="sm" variant={size.trim().toLowerCase() === qs.toLowerCase() ? 'default' : 'outline'} class="h-6 px-2 text-xs" onclick={() => size = qs}>{qs}</Button>{/each}
        </div>
       {/if}
      </div>
      <div class="field"><span class="label">Symbol (optional)</span>
       <div class="flex flex-wrap items-center gap-2">
        {#if prefs.symbolImage}<img src={prefs.symbolImage} alt="Symbol" class="size-9 rounded border object-contain"/><Button type="button" size="sm" variant="ghost" onclick={() => prefs.symbolImage = ''}><X data-icon="inline-start"/>Remove image</Button>
        {:else}<Input class="w-28" maxlength={6} placeholder="Text: 916" bind:value={prefs.symbolText}/><span class="label">or</span>{/if}
        <label class="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-md border px-2.5 text-sm hover:bg-muted"><ImagePlus class="size-4"/>Image<input type="file" accept="image/png,image/jpeg,image/webp" class="sr-only" onchange={pickImage}/></label>
       </div>
      </div>
     </div>

     <div class="grid gap-2 sm:grid-cols-3">
      <label class={['flex items-start gap-3 rounded-md border p-3', prefs.autoPrint && 'border-emerald-300 bg-emerald-50/60']}>
       <Checkbox class="mt-1" bind:checked={prefs.autoPrint}/>
       <span class="grid gap-0.5"><span class="flex items-center gap-1.5 font-medium"><Zap class="size-4"/>Auto-print</span><span class="label">{instantReason ? `Instant Print is off (${instantReason}): labels print with Print all.` : 'Prints on AnnexOne Desktop’s label printer as soon as added.'}</span></span>
      </label>
      {#if canStock}
       <label class={['flex items-start gap-3 rounded-md border p-3', prefs.autoStock && 'border-emerald-300 bg-emerald-50/60']}>
        <Checkbox class="mt-1" bind:checked={prefs.autoStock}/>
        <span class="grid gap-0.5"><span class="flex items-center gap-1.5 font-medium"><PackagePlus class="size-4"/>Add to stock</span><span class="label">Adds each weighed label to product stock (leave off if purchase stock is already in stock).</span></span>
       </label>
       {#if canRack}
        <label class={['flex items-start gap-3 rounded-md border p-3', prefs.autoRack && prefs.storeInBox && selectedRack && 'border-sky-300 bg-sky-50/60']}>
         <Checkbox class="mt-1" bind:checked={prefs.autoRack}/>
         <span class="grid gap-0.5"><span class="flex items-center gap-1.5 font-medium"><Box class="size-4"/>Add to rack / box</span><span class="label">{prefs.storeInBox && selectedRack ? `Places each label in ${selectedRack.name}${prefs.autoStock ? ' & product stock' : ' only (stock unchanged)'}.` : 'Enable Store in Box / Rack above and pick a rack.'}</span></span>
        </label>
       {/if}
      {/if}
     </div>
    </div>

    <!-- Preview + Product-wise download / print -->
    <div class="grid content-start gap-2">
     {#if hasFeature('printing') && layouts.length}
      <label class="field"><span class="label flex items-center gap-1.5"><LayoutTemplate class="size-3.5"/>Print with</span>
       <NativeSelect class="w-full" bind:value={prefs.layoutId} aria-label="Label layout">
        <option value="">AnnexOne label (PDF)</option>
        {#each layouts as l (l.id)}<option value={l.id}>{l.name}{l.preset ? ' · built in' : ` · ${l.type}`}</option>{/each}
       </NativeSelect>
      </label>
     {/if}
     <span class="label">Label · {presetName}{layout ? ` · ${layout.name}` : ''}</span>
     {#if layout}
      <div class="w-full overflow-hidden rounded-md border bg-white shadow-xs" style:aspect-ratio={`${layout.widthMm} / ${layout.heightMm || 25}`} aria-label="Label preview">{@html layoutPreview}</div>
     {:else}
      <div class="relative flex w-full items-center gap-2 overflow-hidden rounded-md border bg-white p-2 shadow-xs" style:aspect-ratio={`${label.w} / ${label.h}`} style:flex-direction={label.w >= label.h ? 'row' : 'column'}>
       {#if preview}<img src={preview} alt="QR code" class={label.w >= label.h ? 'h-full max-w-[45%]' : 'w-[55%]'} style="image-rendering:pixelated"/>{/if}
       <div class={['min-w-0 text-[10px] leading-tight', label.w < label.h && 'text-center']}><div class="truncate text-xs font-semibold" translate="no">{draft.name}</div>{#each linesOf(draft) as t, i (i)}<div class="truncate tabular-nums" translate="no">{t}</div>{/each}</div>
       {#if prefs.symbolImage}<img src={prefs.symbolImage} alt="" class="absolute top-1.5 right-1.5 size-5 object-contain"/>{:else if prefs.symbolText.trim()}<span class="absolute top-1.5 right-1.5 text-[10px] font-bold" translate="no">{prefs.symbolText}</span>{/if}
      </div>
     {/if}
     <code class="label truncate" title="What the QR code holds" translate="no">{code(draft)}</code>
     {#if !layout}<NativeSelect class="w-full" aria-label="Label size" value={presetName} onchange={e => setSize(e.currentTarget.value)}>{#each labelPresets as p (p.name)}<option value={p.name}>{p.name}</option>{/each}{#if !labelPresets.some(p => p.name === presetName)}<option value={presetName}>{presetName}</option>{/if}</NativeSelect>{/if}
     <Button onclick={() => add()} disabled={!!problem} title={problem || 'Enter adds it too'}><Plus data-icon="inline-start"/>Add to table</Button>
     {#if problem}<p class="label">{problem}.</p>{/if}
     <div class="grid grid-cols-2 gap-1.5 pt-1">
      <Button type="button" size="sm" variant="outline" disabled={!picked.id || busy} onclick={() => runBaseProduct('barcode')} title="Download product barcode PNG"><Barcode class="size-3.5"/>Product Barcode</Button>
      <Button type="button" size="sm" variant="outline" disabled={!picked.id || busy} onclick={() => runBaseProduct('qr')} title="Download product QR PNG"><QrCode class="size-3.5"/>Product QR</Button>
      <Button type="button" size="sm" variant="outline" disabled={!picked.id || busy} onclick={() => runBaseProduct('pdf')} title="Download product label PDF"><FileDown class="size-3.5"/>Product PDF</Button>
      <Button type="button" size="sm" variant="outline" disabled={!picked.id || busy} onclick={() => runBaseProduct('print')} title="Print product label"><Printer class="size-3.5"/>Print Product</Button>
     </div>
    </div>
   </div>

   <div class="grid gap-2">
    <div class="flex flex-wrap items-center gap-2"><span class="font-medium">Labels</span><Badge variant="secondary">{total}</Badge>{#if printedCount}<Badge variant="outline" class="border-emerald-300 text-emerald-700"><Check/>{printedCount} printed</Badge>{/if}
     <span class="ml-auto flex flex-wrap gap-2">
      {#if selectedKeys.length}<Button size="sm" variant="destructive" disabled={busy} onclick={() => void removeSelected()}><Trash2 data-icon="inline-start"/>Delete {selectedKeys.length}</Button>{/if}
      <Button size="sm" variant="outline" disabled={!rows.length || busy} onclick={() => run('pdf')}><FileDown data-icon="inline-start"/>PDF</Button>
      <Button size="sm" variant="outline" disabled={!rows.length || busy} onclick={() => run('print')}><Printer data-icon="inline-start"/>Print all</Button>
      {#if !instantReason}<Button size="sm" variant="outline" disabled={!rows.length || busy} onclick={() => run('instant')}><Zap data-icon="inline-start"/>Instant print all</Button>{/if}
      {#if canStock}<Button size="sm" variant="outline" disabled={!unsavedLabels.length || busy || savingLabels} onclick={addLabels} title="Add all generated weighed labels to the database (and match weight ranges when set)"><Tag data-icon="inline-start"/>{savingLabels ? 'Adding…' : 'Add labels'}</Button><Button size="sm" variant="outline" disabled={!batchEligibleRows.length || busy || batchSaving} onclick={() => { batchTargetId = ''; batchCreateOpen = true; }} title="Save this purity’s weighed barcodes as a batch (or add to an existing batch)"><Box data-icon="inline-start"/>Save Batch</Button><Button size="sm" variant="outline" disabled={!unstockedOnly.length || busy} onclick={() => openStock('stock')} title="Add weight to product stock only"><PackagePlus data-icon="inline-start"/>Add to stock</Button>{#if prefs.storeInBox && selectedRack}<Button size="sm" disabled={!unboxedOnly.length || busy} onclick={() => openStock('rack')} title="Place into selected rack/box (can leave product stock unchanged)"><Box data-icon="inline-start"/>Add to {selectedRack.name}</Button>{/if}{/if}
      <Button size="sm" variant="ghost" disabled={!rows.length} onclick={clearRows}><Trash2 data-icon="inline-start"/>Clear</Button>
     </span>
    </div>
    <div class="overflow-x-auto rounded-md border">
     <Table.Root>
      <Table.Header><Table.Row><Table.Head class="w-8"><Checkbox aria-label="Select all labels" checked={rows.length > 0 && selectedKeys.length === rows.length} onCheckedChange={v => selectedKeys = v ? rows.map(r => r.key) : []}/></Table.Head><Table.Head>#</Table.Head><Table.Head>Product</Table.Head><Table.Head>Purity</Table.Head><Table.Head class="text-right">Gross</Table.Head><Table.Head class="text-right">Bag</Table.Head><Table.Head class="text-right">Net</Table.Head><Table.Head>Size</Table.Head>{#if showRangeCol}<Table.Head>Weight range</Table.Head>{/if}<Table.Head>Holds</Table.Head><Table.Head>Status</Table.Head><Table.Head class="text-right">Labels</Table.Head><Table.Head></Table.Head></Table.Row></Table.Header>
      <Table.Body>
       {#each rows as r, i (r.key)}<Table.Row>
        <Table.Cell><Checkbox aria-label={`Select row ${i + 1}`} checked={selectedKeys.includes(r.key)} onCheckedChange={v => selectedKeys = v ? [...selectedKeys, r.key] : selectedKeys.filter(k => k !== r.key)}/></Table.Cell>
        <Table.Cell class="tabular-nums">{i + 1}</Table.Cell>
        <Table.Cell><div class="font-medium" translate="no">{r.name}</div><code class="label" translate="no">{code(r)}</code></Table.Cell>
        <Table.Cell class="tabular-nums">{r.touchBps ? percent(r.touchBps) : '—'}</Table.Cell>
        <Table.Cell class="text-right tabular-nums">{r.mode === 'weight' ? w(r.grossMg, unitOf(settings, r.metal), r.precision ?? prec) : '—'}</Table.Cell>
        <Table.Cell class="text-right tabular-nums">{r.mode === 'weight' && r.bagMg ? w(r.bagMg, unitOf(settings, r.metal), r.precision ?? prec) : '—'}</Table.Cell>
        <Table.Cell class="text-right font-medium tabular-nums">{r.mode === 'weight' ? w(r.netMg, unitOf(settings, r.metal), r.precision ?? prec) : '—'}</Table.Cell>
        <Table.Cell>{r.size || '—'}</Table.Cell>
        {#if showRangeCol}<Table.Cell class="text-xs">{r.rangeLabel || '—'}</Table.Cell>{/if}
        <Table.Cell>{r.mode === 'weight' ? 'Weighed' : 'Code only'}</Table.Cell>
        <Table.Cell><div class="flex flex-wrap gap-1">
         {#if r.printed === 'yes'}<Badge class="bg-emerald-600 text-white hover:bg-emerald-600"><Check/>Printed</Badge>
         {:else if r.printed === 'busy'}<Badge variant="outline">Printing…</Badge>
         {:else if r.printed === 'failed'}<Badge variant="destructive">Not printed</Badge>
         {:else}<Badge variant="outline" class="text-muted-foreground">Not printed yet</Badge>{/if}
         {#if r.stocked}<Badge variant="secondary">In stock</Badge>{/if}
         {#if r.boxed}<Badge variant="outline" class="border-sky-300 text-sky-700">In box</Badge>{/if}
         {#if r.labelId}<Badge variant="outline" class="border-sky-300 text-sky-700">Saved</Badge>{/if}
        </div></Table.Cell>
        <Table.Cell class="text-right"><Input type="number" min="1" max="500" step="1" class="ml-auto h-8 w-16 text-right" aria-label={`Labels of row ${i + 1}`} bind:value={r.copies}/></Table.Cell>
        <Table.Cell class="whitespace-nowrap text-right">{#if !instantReason}<Button size="icon" variant="ghost" aria-label={`${r.printed === 'failed' ? 'Print again' : 'Instant print'} row ${i + 1}`} title={r.printed === 'failed' ? 'Print again' : 'Instant print'} disabled={busy || r.printed === 'busy'} onclick={() => run('instant', [r])}>{#if r.printed === 'failed'}<RotateCcw/>{:else}<Zap/>{/if}</Button>{/if}<Button size="icon" variant="ghost" aria-label={`Remove row ${i + 1}`} onclick={() => remove(r.key)}><Trash2/></Button></Table.Cell>
       </Table.Row>
       {:else}<Table.Row><Table.Cell colspan={showRangeCol ? 13 : 12} class="py-6 text-center text-muted-foreground">No labels yet. {prefs.mode === 'weight' ? 'Put a piece on the scale, or type its weight, then Add to table.' : 'Pick a product, then Add to table.'}</Table.Cell></Table.Row>{/each}
      </Table.Body>
     </Table.Root>
    </div>
   </div>

   <!-- Saved Batches for this product / touch -->
   <div class="grid gap-2 rounded-md border p-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
     <div class="flex flex-wrap items-center gap-2">
      <span class="font-medium">Batches</span>
      <Badge variant="secondary">{visibleBatches.length}</Badge>
      {#if !imit && touchBps}<span class="label text-xs">for {percent(touchBps)} purity (one purity can have many batches)</span>{/if}
     </div>
     {#if !imit && touchBps}
      <ToggleGroup.Root type="single" variant="outline" size="sm" value={batchFilterTouch} onValueChange={v => { if (v) batchFilterTouch = v as 'current' | 'all'; }} aria-label="Filter batches by purity">
       <ToggleGroup.Item value="current" class="px-2.5">This purity ({percent(touchBps)})</ToggleGroup.Item>
       <ToggleGroup.Item value="all" class="px-2.5">All purities</ToggleGroup.Item>
      </ToggleGroup.Root>
     {/if}
    </div>
    {#if batchesBusy}
     <p class="label text-xs">Loading batches…</p>
    {:else if visibleBatches.length}
     <div class="grid gap-1.5 sm:grid-cols-2 lg:grid-cols-3">
      {#each visibleBatches as b (b.id)}
       <div class="flex items-center justify-between gap-2 rounded-md border bg-white px-3 py-2 text-xs">
        <div class="min-w-0">
         <div class="flex flex-wrap items-center gap-1.5">
          <span class="truncate font-medium">{b.name}</span>
          {#if b.notFinished}<Badge variant="outline" class="border-amber-400 bg-amber-50 px-1.5 py-0 text-[10px] text-amber-800">Not finished product</Badge>{/if}
         </div>
         <div class="label truncate tabular-nums">{b.touchBps ? `${percent(b.touchBps)} · ` : ''}{b.labelCount} pc{b.labelCount === 1 ? '' : 's'} · {grams(b.totalNetMg)}{b.rackName ? ` · ${b.rackName}` : ''}</div>
        </div>
        <div class="flex shrink-0 items-center gap-1">
         <Button type="button" size="sm" variant="outline" class="h-7 px-2 text-xs" onclick={() => void openBatch(b)}>View / edit</Button>
         {#if canStock}<Button type="button" size="icon" variant="ghost" class="size-7 text-destructive" aria-label={`Delete batch ${b.name}`} onclick={() => void deleteBatch(b)}><Trash2 class="size-3.5"/></Button>{/if}
        </div>
       </div>
      {/each}
     </div>
    {:else}
     <p class="label text-xs">No batches yet{!imit && touchBps && batchFilterTouch === 'current' ? ` at ${percent(touchBps)}` : ''}. Add weighed labels above and click <strong>Save Batch</strong> to see all barcodes together in one view.</p>
    {/if}
   </div>
  </div>
</div>

<Dialog.Root bind:open={batchCreateOpen}>
 <Dialog.Content class="sm:max-w-md">
  <Dialog.Header>
   <Dialog.Title>Save as Batch</Dialog.Title>
   <Dialog.Description>Save {batchEligibleRows.length} weighed barcode{batchEligibleRows.length === 1 ? '' : 's'} for <strong>{picked.name}</strong>{!imit && touchBps ? ` at ${percent(touchBps)}` : ''} into a new or existing batch.</Dialog.Description>
  </Dialog.Header>
  <form class="grid gap-3" onsubmit={e => { e.preventDefault(); void createBatch(); }}>
   {#if visibleBatches.length}
    <label class="field">
     <span class="label">Save into</span>
     <NativeSelect class="w-full" bind:value={batchTargetId}>
      <option value="">Create a new batch</option>
      {#each visibleBatches as b (b.id)}<option value={b.id}>Add to: {b.name} ({b.labelCount} pcs{b.notFinished ? ' · Not finished' : ''})</option>{/each}
     </NativeSelect>
    </label>
   {/if}
   {#if !batchTargetId}
    <label class="field"><span class="label">Batch name (optional)</span><Input maxlength={80} placeholder="e.g. Morning tray, Upcoming stock" bind:value={batchName}/></label>
    <label class="flex cursor-pointer items-start gap-2.5 rounded-md border p-2.5 text-sm">
     <Checkbox class="mt-0.5" bind:checked={batchNotFinished}/>
     <span><span class="font-medium">Not finished product</span><span class="label block text-xs">Tick if these pieces are raw / upcoming stock and not finished products yet.</span></span>
    </label>
   {/if}
   <div class="flex justify-end gap-2"><Button type="button" variant="ghost" onclick={() => batchCreateOpen = false}>Cancel</Button><Button type="submit" disabled={batchSaving || !batchEligibleRows.length}>{batchSaving ? 'Saving…' : batchTargetId ? 'Add to Batch' : 'Save Batch'}</Button></div>
  </form>
 </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={activeBatchOpen}>
 <Dialog.Content class="max-h-[90vh] overflow-y-auto sm:max-w-4xl">
  <Dialog.Header>
   <Dialog.Title class="flex flex-wrap items-center gap-2">
    <span>{activeBatch?.name ?? 'Batch'}{#if activeBatch?.touchBps} · {percent(activeBatch.touchBps)}{/if}</span>
    {#if activeBatch?.notFinished}<Badge variant="outline" class="border-amber-400 bg-amber-50 text-amber-800">Not finished product</Badge>{/if}
   </Dialog.Title>
   <Dialog.Description>{picked.name} · {activeBatchLabels.length} active barcode{activeBatchLabels.length === 1 ? '' : 's'} · {grams(activeBatch?.totalNetMg ?? 0)}{activeBatch?.rackName ? ` · ${activeBatch.rackName}` : ''}</Dialog.Description>
  </Dialog.Header>
  {#if canStock && activeBatch}
   <div class="flex flex-wrap items-end gap-2 rounded-md border bg-muted/30 p-2.5">
    <label class="field min-w-40 flex-1"><span class="label">Batch name</span><Input maxlength={80} bind:value={editBatchName}/></label>
    <label class="flex h-9 cursor-pointer items-center gap-2 rounded-md border bg-white px-2.5 text-xs font-medium"><Checkbox bind:checked={editBatchNotFinished}/>Not finished product</label>
    <Button type="button" size="sm" disabled={batchUpdating} onclick={() => void updateBatchDetails()}>{batchUpdating ? 'Saving…' : 'Update batch'}</Button>
   </div>
  {/if}
  {#if activeBatchBusy}
   <p class="label py-4">Loading barcodes…</p>
  {:else}
   <div class="flex flex-wrap items-center justify-between gap-2">
    <div class="flex flex-wrap items-center gap-1.5">
     {#if selectedBatchLabelIds.length && canStock}
      <Button type="button" size="sm" variant="destructive" onclick={() => void deleteBatchLabels([...selectedBatchLabelIds])}><Trash2 data-icon="inline-start"/>Delete {selectedBatchLabelIds.length}</Button>
     {/if}
     {#if canStock && batchEligibleRows.length && activeBatch}
      <Button type="button" size="sm" variant="outline" disabled={batchSaving} onclick={() => void addTableRowsToActiveBatch()}><Plus data-icon="inline-start"/>Add {batchEligibleRows.length} from table</Button>
     {/if}
    </div>
    {#if activeBatchLabels.length}
     <div class="flex flex-wrap gap-1.5">
      <Button type="button" size="sm" variant="outline" disabled={busy} onclick={() => run('pdf', batchLabelsToRows(activeBatchLabels))}><FileDown data-icon="inline-start"/>PDF</Button>
      <Button type="button" size="sm" variant="outline" disabled={busy} onclick={() => run('print', batchLabelsToRows(activeBatchLabels))}><Printer data-icon="inline-start"/>Print all</Button>
      {#if !instantReason}<Button type="button" size="sm" variant="outline" disabled={busy} onclick={() => run('instant', batchLabelsToRows(activeBatchLabels))}><Zap data-icon="inline-start"/>Instant print all</Button>{/if}
      {#if canStock && activeBatch}<Button type="button" size="sm" variant="destructive" onclick={() => activeBatch && void deleteBatch(activeBatch)}><Trash2 data-icon="inline-start"/>Delete batch</Button>{/if}
     </div>
    {/if}
   </div>
   {#if activeBatchLabels.length}
    <div class="overflow-x-auto rounded-md border">
     <Table.Root>
      <Table.Header><Table.Row>{#if canStock}<Table.Head class="w-8"><Checkbox aria-label="Select all batch labels" checked={activeBatchLabels.length > 0 && selectedBatchLabelIds.length === activeBatchLabels.length} onCheckedChange={v => selectedBatchLabelIds = v ? activeBatchLabels.map(x => x.id) : []}/></Table.Head>{/if}<Table.Head>#</Table.Head><Table.Head>Tag / Code</Table.Head>{#if !imit}<Table.Head class="text-right">Purity</Table.Head>{/if}<Table.Head class="text-right">Gross</Table.Head><Table.Head class="text-right">Bag</Table.Head><Table.Head class="text-right">Net</Table.Head><Table.Head>Size</Table.Head>{#if canStock}<Table.Head></Table.Head>{/if}</Table.Row></Table.Header>
      <Table.Body>
       {#each activeBatchLabels as lbl, i (lbl.id)}
        <Table.Row>
         {#if canStock}<Table.Cell><Checkbox aria-label={`Select ${lbl.tag}`} checked={selectedBatchLabelIds.includes(lbl.id)} onCheckedChange={v => selectedBatchLabelIds = v ? [...selectedBatchLabelIds, lbl.id] : selectedBatchLabelIds.filter(x => x !== lbl.id)}/></Table.Cell>{/if}
         <Table.Cell class="tabular-nums">{i + 1}</Table.Cell>
         <Table.Cell><code class="text-xs font-medium" translate="no">{lbl.tag}</code></Table.Cell>
         {#if editBatchLabelId === lbl.id}
          {#if !imit}<Table.Cell class="text-right"><Input type="number" min="0" max="100" step="0.01" class="ml-auto h-7 w-20 text-right text-xs" bind:value={editLblTouch}/></Table.Cell>{/if}
          <Table.Cell class="text-right"><Input type="number" min="0" step={stepFor(prec)} class="ml-auto h-7 w-24 text-right text-xs" bind:value={editLblGross}/></Table.Cell>
          <Table.Cell class="text-right"><Input type="number" min="0" step={stepFor(prec)} class="ml-auto h-7 w-20 text-right text-xs" bind:value={editLblBag}/></Table.Cell>
          <Table.Cell class="text-right font-medium tabular-nums">{w(Math.max(0, roundPrecMg(fromUnit(editLblGross, wUnit), wUnit, prec) - roundPrecMg(fromUnit(editLblBag, wUnit), wUnit, prec)))}</Table.Cell>
          <Table.Cell><Input maxlength={24} class="h-7 w-20 text-xs" bind:value={editLblSize}/></Table.Cell>
          <Table.Cell class="whitespace-nowrap text-right">
           <Button type="button" size="sm" variant="outline" class="h-7 px-2 text-xs" disabled={editLblBusy} onclick={() => void saveBatchLabel(lbl)}><Check class="size-3.5"/>Save</Button>
           <Button type="button" size="sm" variant="ghost" class="h-7 px-2 text-xs" onclick={() => editBatchLabelId = ''}>Cancel</Button>
          </Table.Cell>
         {:else}
          {#if !imit}<Table.Cell class="text-right tabular-nums">{lbl.touchBps ? percent(lbl.touchBps) : '—'}</Table.Cell>{/if}
          <Table.Cell class="text-right tabular-nums">{lbl.grossMg ? grams(lbl.grossMg) : '—'}</Table.Cell>
          <Table.Cell class="text-right tabular-nums">{lbl.bagMg ? bagWeight(lbl.bagMg) : '—'}</Table.Cell>
          <Table.Cell class="text-right font-medium tabular-nums">{grams(lbl.netMg)}</Table.Cell>
          <Table.Cell>{lbl.size || '—'}</Table.Cell>
          {#if canStock}
           <Table.Cell class="whitespace-nowrap text-right">
            <Button type="button" size="icon" variant="ghost" class="size-7" title="Edit label" onclick={() => startEditBatchLabel(lbl)}><Pencil class="size-3.5"/></Button>
            <Button type="button" size="icon" variant="ghost" class="size-7 text-destructive" title="Delete label" onclick={() => void deleteBatchLabels([lbl.id])}><Trash2 class="size-3.5"/></Button>
           </Table.Cell>
          {/if}
         {/if}
        </Table.Row>
       {/each}
      </Table.Body>
     </Table.Root>
    </div>
   {:else}
    <p class="label py-4">All barcodes in this batch have been billed or removed.</p>
   {/if}
  {/if}
 </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={stockOpen}>
 <Dialog.Content class="max-h-[90vh] overflow-y-auto sm:max-w-2xl">
  <Dialog.Header>
   <Dialog.Title class="flex items-center gap-2"><PackagePlus class="size-5"/>{stockApplyRack && selectedRack ? (stockApplyStock ? `Add to stock & ${selectedRack.name}` : `Add to ${selectedRack.name}`) : 'Add to stock'}</Dialog.Title>
   <Dialog.Description>Choose whether to add to product stock, place into a rack/box, or both. Untick <strong>Add to product stock</strong> if purchase stock is already in stock.</Dialog.Description>
  </Dialog.Header>
  <div class="grid gap-3">
   <div class="flex flex-wrap gap-3 rounded-md border bg-muted/30 p-3 text-sm">
    <label class="flex cursor-pointer items-center gap-2 font-medium"><Checkbox bind:checked={stockApplyStock}/>Add to product stock</label>
    {#if prefs.storeInBox && selectedRack && canRack}
     <label class="flex cursor-pointer items-center gap-2 font-medium"><Checkbox bind:checked={stockApplyRack}/>Add to rack / box: {selectedRack.name}</label>
    {/if}
   </div>
   {#each stockRows as s, i (s.productId + ':' + i)}
    <div class="grid gap-3 rounded-lg border p-3 sm:grid-cols-[1fr_7rem_8rem_6rem] sm:items-end">
     <div class="min-w-0"><div class="truncate font-medium" translate="no">{s.name}</div><div class="label">{s.labels} label{s.labels === 1 ? '' : 's'} · {s.metal}{s.allStocked ? ' · already added to stock' : ''}</div></div>
     {#if !s.imit}<label class="field"><span class="label">Purity (%)</span><Input type="number" min="0.01" max="100" step="0.01" bind:value={s.touch}/></label>{:else}<div></div>{/if}
     <label class="field"><span class="label">Weight ({s.unit})</span><Input type="number" min="0" step={stepFor(s.precision)} bind:value={s.weight} placeholder={s.imit ? 'Optional' : 'Weight'}/></label>
     {#if s.imit}<label class="field"><span class="label">Pieces</span><Input type="number" min="0" step="1" bind:value={s.pieces}/></label>{:else}<div class="label pb-2 text-right tabular-nums">{s.pieces} pc{s.pieces === 1 ? '' : 's'}</div>{/if}
    </div>
   {/each}
   <div class="flex justify-end gap-2"><Button variant="ghost" onclick={() => stockOpen = false}>Cancel</Button><Button disabled={stocking || !stockRows.length || (!stockApplyStock && !stockApplyRack)} onclick={addStock}><PackagePlus data-icon="inline-start"/>{stocking ? 'Adding…' : stockApplyRack && selectedRack ? (stockApplyStock ? `Add to stock & ${selectedRack.name}` : `Add to ${selectedRack.name}`) : 'Add to stock'}</Button></div>
  </div>
 </Dialog.Content>
</Dialog.Root>
