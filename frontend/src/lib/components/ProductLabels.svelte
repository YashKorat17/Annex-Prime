<script lang="ts">
 import { onDestroy, untrack } from 'svelte';
 import QRCode from 'qrcode';
 import { Check, FileDown, ImagePlus, LayoutTemplate, PackagePlus, Plus, Printer, RotateCcw, Scale, Tag, Trash2, X, Zap } from '@lucide/svelte';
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
 import { getLabelSize, labelPresets, marginFor, setLabelSize } from '$lib/labels';
 import { labelCode, newLabelTag } from '$lib/scan';
 import { layoutLabelsPDF, layoutSvg, type LabelLayout, type LabelVars } from '$lib/layoutlabel';
 import { beep } from '$lib/tone';
 import { canWrite, hasFeature, isImitation, mgPer, percent, settingsOf, unitOf, toUnit, fromUnit, unitStep, grams, type DeviceInput, type ERPRecord, type ProductLabel, type WeightRange, type WeightUnit } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import type { ProductLabelSpec } from '$lib/pdf';
 // Print label (a product's page, or a list's Print label): QR labels for products, a table of them, printed together or each at once.
 //  - With weight: the gross weight comes from the scale on the port AnnexOne Desktop opened (or is typed / fetched via F9),
 //    less the bag weight and any F10 auto-deduction, is the net weight; rounded to the chosen precision (default 2 decimals).
 //    When the scale holds steady for ~1 s, the label can be added automatically.
 //  - Without weight: the code, name and QR code only (touch and size if chosen), as many copies as asked.
 // Print with: AnnexOne's own label (a PDF at the label size below), or any layout from AnnexOne Desktop.
 // touchAt: opened from one touch of the product's stock (its Barcode button), the labels start at that touch and carry it in their code.
 let { open = $bindable(false), product, store, touchAt = 0 }: { open?: boolean; product: ERPRecord; store: WorkspaceStore; touchAt?: number } = $props();
 type Mode = 'weight' | 'plain' | 'range';
 type Precision = 0 | 1 | 2 | 3;
 type PrintState = 'no' | 'busy' | 'yes' | 'failed';
 type Row = { key: string; labelId?: string; productId: string; name: string; code: string; metal: string; touchBps: number; grossMg: number; bagMg: number; netMg: number; precision: Precision; size: string; copies: number; mode: Mode; tag: string; rangeId?: string; rangeLabel?: string; printed: PrintState; stocked: boolean };

 const prefsKey = 'annexprime-label-maker';
 type Prefs = { mode: Mode; bag: number; precision: Precision; steadySec: number; auto: boolean; autoPrint: boolean; autoStock: boolean; symbolText: string; symbolImage: string; showTouch: boolean; showSize: boolean; layoutId: string };
 const loadPrefs = (): Prefs => {
  const base: Prefs = { mode: 'weight', bag: 0, precision: 2, steadySec: 1, auto: false, autoPrint: false, autoStock: false, symbolText: '', symbolImage: '', showTouch: true, showSize: true, layoutId: '' };
  try {
   const raw = JSON.parse(localStorage.getItem(prefsKey) || '{}');
   const mode: Mode = raw.mode === 'plain' ? 'plain' : raw.mode === 'range' ? 'range' : 'weight';
   const precision: Precision = raw.precision === 0 || raw.precision === 1 || raw.precision === 2 || raw.precision === 3 ? raw.precision : 2;
   const steadySec = typeof raw.steadySec === 'number' && raw.steadySec >= 0.5 && raw.steadySec <= 10 ? raw.steadySec : 1;
   return { ...base, ...raw, mode, precision, steadySec };
  } catch { return base; }
 };
 let prefs = $state<Prefs>(loadPrefs());
 $effect(() => { const p = $state.snapshot(prefs); try { localStorage.setItem(prefsKey, JSON.stringify(p)); } catch { /* no storage, or the image is too big for it */ } });

 let products = $derived(store.records.filter(r => r.kind === 'products'));
 let productId = $state('');
 $effect(() => { if (open && !productId) productId = product.id; });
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
 // Touch: one the product holds stock at, or typed; none on an imitation metal.
 let touches = $derived(imit ? [] : [...new Set(picked.stocks.map(s => s.touchBps).filter(Boolean))].sort((a, b) => b - a));
 let touch = $state<number | undefined>();
 let pickedId = $derived(picked.id);
 $effect(() => { void pickedId; untrack(() => { const at = !imit && touchAt && pickedId === product.id ? touchAt : touches[0]; touch = at ? at / 100 : undefined; if (at && at === touchAt) prefs.showTouch = true; resetSteady(); }); });
 let gross = $state<number | undefined>();
 let bagFocused = $state(false);
 let size = $state('');
 let copies = $state(1);
 let touchBps = $derived(imit ? 0 : Math.round((touch || 0) * 100));
 let grossMg = $derived(roundPrecMg(fromUnit(gross, wUnit), wUnit, prec));
 let bagMg = $derived(roundPrecMg(fromUnit(prefs.bag || undefined, wUnit), wUnit, prec));
 let netMg = $derived(roundPrecMg(Math.max(0, grossMg - bagMg), wUnit, prec));
 let productRanges = $derived(picked.weightRanges ?? []);
 let selectedRangeId = $state('');
 $effect(() => { void pickedId; untrack(() => { selectedRangeId = productRanges[0]?.id ?? ''; }); });
 let selectedRange = $derived(productRanges.find(w => w.id === selectedRangeId) ?? productRanges[0]);
 let wrOpen = $state(false);
 let wrName = $state('');
 let wrMin = $state<number | undefined>();
 let wrMax = $state<number | undefined>();
 let wrBusy = $state(false);
 async function saveWeightRange() {
  if (!picked.id || wrBusy) return;
  const minMg = fromUnit(wrMin, wUnit), maxMg = fromUnit(wrMax, wUnit);
  if (maxMg > 0 && maxMg < minMg) { toast.error('Max weight must be at least min weight'); return; }
  if (!wrName.trim() && minMg === 0 && maxMg === 0) { toast.error('Enter a range name or weight'); return; }
  wrBusy = true;
  try {
   const res = await api<Reply<WeightRange[]>>('/labels/weight-range', 'POST', { productId: picked.id, name: wrName.trim(), minMg, maxMg });
   picked.weightRanges = res.data ?? [];
   selectedRangeId = picked.weightRanges[picked.weightRanges.length - 1]?.id ?? '';
   wrName = ''; wrMin = undefined; wrMax = undefined; wrOpen = false;
   toast.success('Weight range added to product');
  } catch (e) { toast.error((e as Error).message); } finally { wrBusy = false; }
 }
 const rangeText = (wr: WeightRange) => `${wr.name ? `${wr.name} (` : ''}${grams(wr.minMg)} – ${wr.maxMg ? grams(wr.maxMg) : '∞'}${wr.name ? ')' : ''}`;
 const w = (mg: number, u: WeightUnit = wUnit, dec: Precision = prec) => fmtPrec(mg, u, dec);
 const code = (r: Pick<Row, 'code' | 'touchBps' | 'netMg' | 'mode' | 'tag' | 'rangeId'>) => labelCode(r.code, { touchBps: (r.mode === 'plain' || r.mode === 'range') && !prefs.showTouch ? 0 : r.touchBps, weightMg: r.mode === 'weight' ? r.netMg : 0, tag: r.mode === 'weight' ? r.tag : '', rangeId: r.mode === 'range' ? r.rangeId : '' });
 function linesOf(r: Row): string[] {
  const u = unitOf(settings, r.metal), d = r.precision ?? prec;
  const out = [r.code];
  if (r.touchBps && (r.mode === 'weight' || prefs.showTouch)) out.push(`Touch ${percent(r.touchBps)}`);
  if (r.mode === 'weight') { out.push(`G ${w(r.grossMg, u, d)}${r.bagMg ? ` · Bag ${w(r.bagMg, u, d)}` : ''}`); out.push(`Net ${w(r.netMg, u, d)}`); }
  if (r.mode === 'range' && r.rangeLabel) out.push(`Range ${r.rangeLabel}`);
  if (r.size && (r.mode === 'weight' || prefs.showSize)) out.push(`Size ${r.size}`);
  return out;
 }
 const specOf = (r: Row): ProductLabelSpec => ({ qr: code(r), name: r.name, lines: linesOf(r), copies: r.copies, symbol: prefs.symbolImage ? { image: prefs.symbolImage } : prefs.symbolText.trim() ? { text: prefs.symbolText.trim() } : undefined });
 // The label being made now, as it would print; its ID is drawn when it is added (the preview shows the one it will get).
 let nextTag = $state(newLabelTag());
 let draft = $derived<Row>({ key: 'draft', productId: picked.id, name: picked.name, code: picked.qrCode || picked.code, metal: picked.metal, touchBps, grossMg, bagMg, netMg, precision: prec, size: size.trim(), copies: prefs.mode === 'weight' ? 1 : Math.max(1, Math.round(copies || 1)), mode: prefs.mode, tag: nextTag, rangeId: prefs.mode === 'range' ? selectedRange?.id : undefined, rangeLabel: prefs.mode === 'range' && selectedRange ? rangeText(selectedRange) : undefined, printed: 'no', stocked: false });
 let problem = $derived(!picked.id ? 'Pick a product' : prefs.mode === 'range' && !selectedRange ? 'Pick or add a weight range' : !imit && draft.mode === 'weight' && !touchBps ? 'Pick or type a touch' : touchBps > 10000 ? 'A touch is up to 100%' : draft.mode === 'weight' && netMg <= 0 ? 'The net weight must be more than zero' : '');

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
 // A label's values as a layout prints them, rounded & formatted at the selected precision.
 function varsOf(r: Row): LabelVars {
  const p = products.find(x => x.id === r.productId), c = store.company, d = r.precision ?? prec;
  return { companyName: c.name, companyPhone: c.phone ?? '', companyCity: c.city ?? '', companyGstin: c.gstin ?? '', name: r.name, code: p?.code ?? r.code, qrCode: code(r), group: p?.group ?? '', category: p?.category ?? '', metal: r.metal, purity: p?.purity ?? '', hsn: p?.hsn ?? '',
   touch: r.touchBps && (r.mode !== 'plain' || prefs.showTouch) ? (r.touchBps / 100).toFixed(2) : '', grossWeight: r.mode === 'weight' ? gramsAt(r.grossMg, d) : '', lessWeight: r.mode === 'weight' ? gramsAt(r.bagMg, d) : '', netWeight: r.mode === 'weight' ? gramsAt(r.netMg, d) : '',
   pieces: r.mode === 'weight' ? '1' : String(r.copies || 1), size: r.size && (r.mode !== 'plain' || prefs.showSize) ? r.size : '', mark: prefs.symbolText.trim(), wastage: p?.saleWastageBps ? (p.saleWastageBps / 100).toFixed(2) : '' };
 }
 // What an Instant Print job sends over the product's own values.
 const jobData = (r: Row) => { const v = varsOf(r); return { qrCode: v.qrCode, touch: v.touch, grossWeight: v.grossWeight, lessWeight: v.lessWeight, netWeight: v.netWeight, pieces: v.pieces, size: v.size, mark: v.mark }; };

 let preview = $state('');
 let layoutPreview = $state('');
 $effect(() => { const text = code(draft); void QRCode.toDataURL(text, { width: 200, margin: 1 }).then(u => preview = u).catch(() => preview = ''); });
 $effect(() => { const l = layout, v = varsOf(draft); if (!l) { layoutPreview = ''; return; } void layoutSvg(l, v).then(s => layoutPreview = s).catch(() => layoutPreview = ''); });

 let rows = $state<Row[]>([]);
 let label = $state(getLabelSize('product'));
 function setSize(name: string) { const p = labelPresets.find(x => x.name === name); if (!p) return; label = { w: p.w, h: p.h, m: marginFor(p.w, p.h) }; setLabelSize('product', label); }
 let presetName = $derived(layout ? `${layout.widthMm} × ${layout.heightMm || 25} mm` : labelPresets.find(p => p.w === label.w && p.h === label.h)?.name ?? `${label.w} × ${label.h} mm`);

 // Instant Print: AnnexOne Desktop's label printer (Settings → Printing & I/O Devices → Labels).
 let instantReason = $derived(instantOff(store.printingDevices));
 let busy = $state(false);
 async function build(list: Row[]) {
  if (layout) return layoutLabelsPDF(layout, list.map(r => ({ vars: varsOf(r), copies: r.copies })));
  const { buildProductLabelsPDF } = await import('$lib/pdf'); return buildProductLabelsPDF(list.map(specOf), label);
 }
 const mark = (list: Row[], state: PrintState) => { for (const r of list) { const row = rows.find(x => x.key === r.key); if (row) row.printed = state; } };
 // Instant Print: each label through its layout, or all of them as one PDF; the rows show Printing…, then Printed or Not printed.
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
  try { if (what === 'instant') await instant(list); else { const { document, filename } = await build(list); if (what === 'pdf') document.save(filename); else { printInBrowser(document, filename); mark(list, 'yes'); } } }
  catch (e) { toast.error((e as Error).message); } finally { busy = false; }
 }
 function saveLabelToRange(row: Row) {
  if (row.mode !== 'weight' || !row.tag || row.netMg <= 0 || row.labelId) return;
  void api<Reply<ProductLabel>>('/labels', 'POST', {
   productId: row.productId, tag: row.tag, touchBps: row.touchBps,
   grossMg: row.grossMg, bagMg: row.bagMg, netMg: row.netMg, size: row.size
  }).then(res => {
   const target = rows.find(x => x.key === row.key);
   if (target) target.labelId = res.data.id;
  }).catch(() => { /* keep label in table even if offline */ });
 }
 function add(auto = false) {
  if (problem) { if (!auto) toast.error(problem); return; }
  const row: Row = { ...draft, key: crypto.randomUUID(), tag: draft.mode === 'weight' ? nextTag : '' };
  rows.push(row);
  nextTag = newLabelTag();
  if (prefs.mode === 'weight' && live !== null && live > 0) armed = false;
  if (auto) beep();
  // Auto-add to stock: when enabled, immediately add weighed (or imitation piece) weight to product stock.
  if (prefs.autoStock && canStock && picked.id) {
   const canAutoStock = row.mode === 'weight' && row.netMg > 0 && (imit || row.touchBps > 0);
   const canImitPlain = row.mode === 'plain' && imit && row.copies > 0;
   if (canAutoStock || canImitPlain) {
    void store.action(picked, 'stock', {
     delta: row.mode === 'weight' ? row.netMg : 0,
     pieces: imit ? (row.mode === 'weight' ? 1 : row.copies) : 0,
     touchBps: imit ? 0 : row.touchBps,
     reason: `Generate barcode: ${row.tag || row.name}`
    }).then(() => {
     const target = rows.find(x => x.key === row.key);
     if (target) target.stocked = true;
    }).catch(e => toast.error((e as Error).message || 'Could not add to stock'));
   }
  }
  // Auto-print: every label added, by the scale or by hand, goes to the label printer at once.
  if (prefs.autoPrint) { if (instantReason) toast.error(`Not printed: Instant Print is off (${instantReason})`, { id: 'auto-print-off' }); else void instant([row], true); }
  if (prefs.mode !== 'weight') size = '';
 }
 function remove(key: string) {
  const row = rows.find(r => r.key === key);
  if (row?.labelId) void api(`/labels/${row.labelId}`, 'DELETE').catch(() => {});
  rows = rows.filter(r => r.key !== key);
 }

 // The scale: shared stream, F9/F10 settings, auto-deduction, and ~1 second steady auto-add.
 // Once a label is generated, it stays disarmed until the scale returns to zero (0) before the next piece can generate.
 let live = $derived(scale.deductedWeightMg());
 let follow = $state(true);
 let steadyTimer: ReturnType<typeof setTimeout> | null = null;
 let armed = $state(true);
 let lastAdded = -1, steadyTarget = -1;
 function resetSteady() {
  if (steadyTimer) { clearTimeout(steadyTimer); steadyTimer = null; }
  armed = true;
  lastAdded = -1;
  steadyTarget = -1;
 }
 function heard(d: DeviceInput) {
  if (!open || prefs.mode !== 'weight') return;
  const raw = scale.rawWeightMg(d);
  if (raw === null) return;
  const mg = roundPrecMg(scale.applyDeduction(raw), wUnit, prec);
  if (follow) gross = Number((mg / mgPer(wUnit)).toFixed(prec));
  // Mandatory zero first: only re-arm after the scale comes back to zero.
  if (!armed && (raw <= 0 || mg <= 0)) armed = true;
  if (!prefs.auto || !armed || mg <= bagMg) {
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
    if (!open || prefs.mode !== 'weight' || !prefs.auto || !armed) return;
    if (steadyTarget > bagMg) {
     armed = false;
     lastAdded = steadyTarget;
     if (follow) gross = Number((steadyTarget / mgPer(wUnit)).toFixed(prec));
     add(true);
    }
   }, delayMs);
  }
 }
 $effect(() => {
  if (!open || !hasFeature('printing')) { resetSteady(); return; }
  const release = scale.acquire(heard);
  return () => { release(); resetSteady(); };
 });
 onDestroy(() => resetSteady());

 function applyF9() {
  if (prefs.mode !== 'weight') return;
  const r = scale.readF9();
  if (r.error) { toast.error(r.error); return; }
  if (r.field === 'pieces' || r.weightMg === undefined) { toast.error('Switch F9 setting (F10) to Weight or Unit weight for barcode weights'); return; }
  const val = Number((roundPrecMg(r.weightMg, wUnit, prec) / mgPer(wUnit)).toFixed(prec));
  if (bagFocused) {
   prefs.bag = val;
   toast.success(`Bag weight ${val.toFixed(prec)} ${wUnit} loaded`, { duration: 1500 });
  } else {
   follow = false;
   gross = val;
   toast.success(`Weight ${val.toFixed(prec)} ${wUnit} loaded`, { duration: 1500 });
  }
 }
 function onWinKey(e: KeyboardEvent) {
  if (open && e.key === 'F9' && prefs.mode === 'weight' && hasFeature('printing')) {
   e.preventDefault();
   applyF9();
  }
 }

 // The symbol's image is kept small (96 px), as it prints a few millimetres wide and lives in this browser's storage.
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

 // Add to stock: the table's labels not yet in stock, a row for each product and touch with its weight (and pieces), to check and change.
 type StockRow = { productId: string; name: string; metal: string; imit: boolean; unit: WeightUnit; precision: Precision; touch: number | undefined; weight: number | undefined; pieces: number; labels: number; keys: string[] };
 let stockOpen = $state(false);
 let stockRows = $state<StockRow[]>([]);
 let stocking = $state(false);
 let canStock = $derived(!!store.user && canWrite(store.user.role, 'products'));
 let unstocked = $derived(rows.filter(r => !r.stocked));
 let unsavedLabels = $derived(rows.filter(r => r.mode === 'weight' && r.netMg > 0 && !r.labelId));
 let savingLabels = $state(false);
 async function addLabels() {
  if (!unsavedLabels.length || savingLabels) return;
  savingLabels = true;
  let saved = 0;
  try {
   for (const r of unsavedLabels) {
    const res = await api<Reply<ProductLabel>>('/labels', 'POST', {
     productId: r.productId, tag: r.tag, touchBps: r.touchBps,
     grossMg: r.grossMg, bagMg: r.bagMg, netMg: r.netMg, size: r.size
    });
    const target = rows.find(x => x.key === r.key);
    if (target) target.labelId = res.data.id;
    saved++;
   }
   toast.success(saved === 1 ? 'Added 1 label to database' : `Added ${saved} labels to database`);
  } catch (e) { toast.error((e as Error).message || 'Could not save labels'); } finally { savingLabels = false; }
 }
 function openStock() {
  const out: StockRow[] = [];
  for (const r of unstocked) {
   const im = isImitation(settings, r.metal), unit = unitOf(settings, r.metal), touchBps = im ? 0 : r.touchBps, dec = r.precision ?? prec;
   let s = out.find(x => x.productId === r.productId && Math.round((x.touch || 0) * 100) === touchBps);
   if (!s) { s = { productId: r.productId, name: r.name, metal: r.metal, imit: im, unit, precision: dec, touch: im ? undefined : touchBps ? touchBps / 100 : undefined, weight: 0, pieces: 0, labels: 0, keys: [] }; out.push(s); }
   const pcs = r.mode === 'weight' ? 1 : r.copies;
   s.weight = Number(((s.weight || 0) + (r.mode === 'weight' ? toUnit(r.netMg, unit) : 0)).toFixed(dec)); s.pieces += pcs; s.labels += r.copies; s.keys.push(r.key);
  }
  for (const s of out) if (!s.weight) s.weight = undefined;
  stockRows = out; stockOpen = true;
 }
 async function addStock() {
  for (const s of stockRows) {
   if (!s.imit && (!s.touch || s.touch <= 0 || s.touch > 100)) { toast.error(`Enter the touch of ${s.name} (0.01–100%)`); return; }
   if (!s.imit && !(s.weight && s.weight > 0)) { toast.error(`Enter the weight of ${s.name} to add`); return; }
   if (s.imit && !(s.weight && s.weight > 0) && s.pieces < 1) { toast.error(`Enter the weight or pieces of ${s.name}`); return; }
  }
  stocking = true;
  let done = 0;
  try {
   for (const s of stockRows) {
    const p = products.find(x => x.id === s.productId); if (!p) continue;
    await store.action(p, 'stock', { delta: fromUnit(s.weight, s.unit), pieces: s.imit ? s.pieces : 0, touchBps: s.imit ? 0 : Math.round((s.touch || 0) * 100), reason: `Print label: ${s.labels} label${s.labels === 1 ? '' : 's'}` });
    for (const key of s.keys) {
     const row = rows.find(x => x.key === key);
     if (row) row.stocked = true;
    }
    done++;
   }
   toast.success(done === 1 ? `Added to the stock of ${stockRows[0].name}` : `Added to the stock of ${done} products`);
   stockOpen = false;
  } catch (e) { toast.error((e as Error).message); } finally { stocking = false; }
 }
</script>

<svelte:window onkeydown={onWinKey} />

<Dialog.Root bind:open>
 <Dialog.Content class="max-h-[94vh] overflow-y-auto sm:max-w-5xl">
  <Dialog.Header>
   <Dialog.Title class="flex items-center gap-2"><Tag class="size-5"/>Generate Barcode</Dialog.Title>
   <Dialog.Description>Make labels for any product, check them in the table, then print them together. Press F9 to get scale weight, or F10 for scale settings &amp; auto-deduction.</Dialog.Description>
  </Dialog.Header>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="grid gap-4" onkeydown={keys}>
   <div class="flex flex-wrap items-center justify-between gap-2">
    <ToggleGroup.Root type="single" variant="outline" value={prefs.mode} onValueChange={v => { if (v) prefs.mode = v as Mode; }} class="flex-wrap justify-start" aria-label="What the label holds">
     <ToggleGroup.Item value="weight" class="px-3"><Scale/>With weight</ToggleGroup.Item>
     <ToggleGroup.Item value="plain" class="px-3"><Tag/>Without weight</ToggleGroup.Item>
     <ToggleGroup.Item value="range" class="px-3"><PackagePlus/>Weight range</ToggleGroup.Item>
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
      {#if !imit}<label class="field"><span class="label">Touch (%)</span><Input type="number" min="0.01" max="100" step="0.01" list="label-touches" bind:value={touch}/><datalist id="label-touches">{#each touches as t (t)}<option value={t / 100}></option>{/each}</datalist></label>{/if}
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
        <label class="field"><span class="label">Gross ({wUnit})</span><Input type="number" min="0" step={stepFor(prec)} bind:value={gross} onfocus={() => (bagFocused = false)} oninput={() => follow = false}/></label>
        <label class="field"><span class="label">Bag ({wUnit})</span><Input type="number" min="0" step={stepFor(prec)} bind:value={prefs.bag} onfocus={() => (bagFocused = true)}/></label>
        <div class="field"><span class="label">Net ({wUnit})</span><div class="flex h-9 items-center rounded-md bg-muted px-2.5 font-medium tabular-nums">{w(netMg)}</div></div>
       </div>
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
     {:else if prefs.mode === 'range'}
      <div class="grid gap-3 rounded-md border p-3">
       <div class="flex flex-wrap items-center justify-between gap-2">
        <span class="font-medium">Weight range barcode</span>
        {#if canStock}<Button type="button" size="sm" variant="outline" onclick={() => wrOpen = !wrOpen}><Plus data-icon="inline-start"/>{wrOpen ? 'Cancel' : 'Add weight range'}</Button>{/if}
       </div>
       {#if productRanges.length}
        <label class="field"><span class="label">Weight range</span>
         <NativeSelect class="w-full" bind:value={selectedRangeId} aria-label="Weight range">
          {#each productRanges as wr (wr.id)}<option value={wr.id}>{rangeText(wr)}</option>{/each}
         </NativeSelect>
        </label>
       {:else}<p class="label">This product has no weight ranges yet. Add one above to generate a weight range barcode.</p>{/if}
       <div class="flex flex-wrap items-end gap-x-4 gap-y-2">
        <label class="field w-28"><span class="label">Labels</span><Input type="number" min="1" max="500" step="1" bind:value={copies}/></label>
        {#if !imit}<label class="flex h-9 items-center gap-2"><Checkbox bind:checked={prefs.showTouch}/>Touch</label>{/if}
        <label class="flex h-9 items-center gap-2"><Checkbox bind:checked={prefs.showSize}/>Size</label>
       </div>
       <p class="label">Scanning this barcode loads every active piece inside this weight range at once.</p>
      </div>
     {:else}
      <div class="flex flex-wrap items-end gap-x-4 gap-y-2">
       <label class="field w-28"><span class="label">Labels</span><Input type="number" min="1" max="500" step="1" bind:value={copies}/></label>
       {#if !imit}<label class="flex h-9 items-center gap-2"><Checkbox bind:checked={prefs.showTouch}/>Touch</label>{/if}
       <label class="flex h-9 items-center gap-2"><Checkbox bind:checked={prefs.showSize}/>Size</label>
      </div>
      <p class="label">The code, name and QR code{prefs.showTouch && !imit ? ', with the touch' : ''}; no weight, bags or net weight.</p>
     {/if}

     {#if canStock && prefs.mode !== 'range'}
      <div class="flex flex-wrap items-center justify-between gap-2">
       <span class="label">Weight ranges: {productRanges.length ? productRanges.map(rangeText).join(', ') : 'none'}</span>
       <Button type="button" size="sm" variant="outline" onclick={() => wrOpen = !wrOpen}><Plus data-icon="inline-start"/>{wrOpen ? 'Cancel' : 'Add weight range'}</Button>
      </div>
     {/if}

     {#if wrOpen && canStock}
      <div class="grid grid-cols-[1fr_6.5rem_6.5rem_auto] items-end gap-2 rounded-md border bg-muted/30 p-3">
       <label class="field"><span class="label">Range name (optional)</span><Input maxlength={80} placeholder="e.g. 50-60 g" bind:value={wrName}/></label>
       <label class="field"><span class="label">Min ({wUnit})</span><Input type="number" min="0" step={unitStep(wUnit)} placeholder="0" bind:value={wrMin}/></label>
       <label class="field"><span class="label">Max ({wUnit})</span><Input type="number" min="0" step={unitStep(wUnit)} placeholder="No limit" bind:value={wrMax}/></label>
       <Button type="button" size="sm" disabled={wrBusy} onclick={saveWeightRange}>{wrBusy ? 'Saving…' : 'Save'}</Button>
      </div>
     {/if}

     <div class="grid gap-3 sm:grid-cols-[10rem_1fr]">
      <label class="field"><span class="label">Size (optional)</span><Input maxlength={12} placeholder="18 in, 7" bind:value={size}/></label>
      <div class="field"><span class="label">Symbol (optional)</span>
       <div class="flex flex-wrap items-center gap-2">
        {#if prefs.symbolImage}<img src={prefs.symbolImage} alt="Symbol" class="size-9 rounded border object-contain"/><Button type="button" size="sm" variant="ghost" onclick={() => prefs.symbolImage = ''}><X data-icon="inline-start"/>Remove image</Button>
        {:else}<Input class="w-28" maxlength={6} placeholder="Text: 916" bind:value={prefs.symbolText}/><span class="label">or</span>{/if}
        <label class="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-md border px-2.5 text-sm hover:bg-muted"><ImagePlus class="size-4"/>Image<input type="file" accept="image/png,image/jpeg,image/webp" class="sr-only" onchange={pickImage}/></label>
       </div>
      </div>
     </div>

     <!-- Auto-print and Add to stock: on their own, so each label added prints or stocks at once. -->
     <div class="grid gap-2 sm:grid-cols-2">
      <label class={['flex items-start gap-3 rounded-md border p-3', prefs.autoPrint && 'border-emerald-300 bg-emerald-50/60']}>
       <Checkbox class="mt-1" bind:checked={prefs.autoPrint}/>
       <span class="grid gap-0.5"><span class="flex items-center gap-1.5 font-medium"><Zap class="size-4"/>Auto-print</span><span class="label">{instantReason ? `Instant Print is off (${instantReason}): labels are added to the table and print with Print all.` : 'Each label prints on AnnexOne Desktop’s label printer as soon as it is added.'}</span></span>
      </label>
      {#if canStock}
       <label class={['flex items-start gap-3 rounded-md border p-3', prefs.autoStock && 'border-emerald-300 bg-emerald-50/60']}>
        <Checkbox class="mt-1" bind:checked={prefs.autoStock}/>
        <span class="grid gap-0.5"><span class="flex items-center gap-1.5 font-medium"><PackagePlus class="size-4"/>Add to stock also</span><span class="label">Yes: automatically adds each generated weighed label to the product’s stock.</span></span>
       </label>
      {/if}
     </div>
    </div>

    <!-- The label as it prints: a Desktop layout drawn to its own size, or AnnexOne's label to the label size. -->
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
    </div>
   </div>

   <div class="grid gap-2">
    <div class="flex flex-wrap items-center gap-2"><span class="font-medium">Labels</span><Badge variant="secondary">{total}</Badge>{#if printedCount}<Badge variant="outline" class="border-emerald-300 text-emerald-700"><Check/>{printedCount} printed</Badge>{/if}
     <span class="ml-auto flex flex-wrap gap-2">
      <Button size="sm" variant="outline" disabled={!rows.length || busy} onclick={() => run('pdf')}><FileDown data-icon="inline-start"/>PDF</Button>
      <Button size="sm" variant="outline" disabled={!rows.length || busy} onclick={() => run('print')}><Printer data-icon="inline-start"/>Print all</Button>
      {#if !instantReason}<Button size="sm" variant="outline" disabled={!rows.length || busy} onclick={() => run('instant')}><Zap data-icon="inline-start"/>Instant print all</Button>{/if}
      {#if canStock}<Button size="sm" variant="outline" disabled={!unsavedLabels.length || busy || savingLabels} onclick={addLabels} title="Add all generated weighed labels to the database (and match weight ranges when set)"><Tag data-icon="inline-start"/>{savingLabels ? 'Adding…' : 'Add labels'}</Button><Button size="sm" disabled={!unstocked.length || busy} onclick={openStock} title="Add weight only to the products’ stock"><PackagePlus data-icon="inline-start"/>Add to stock</Button>{/if}
      <Button size="sm" variant="ghost" disabled={!rows.length} onclick={() => rows = []}><Trash2 data-icon="inline-start"/>Clear</Button>
     </span>
    </div>
    <div class="overflow-x-auto rounded-md border">
     <Table.Root>
      <Table.Header><Table.Row><Table.Head>#</Table.Head><Table.Head>Product</Table.Head><Table.Head>Touch</Table.Head><Table.Head class="text-right">Gross</Table.Head><Table.Head class="text-right">Bag</Table.Head><Table.Head class="text-right">Net</Table.Head><Table.Head>Size</Table.Head><Table.Head>Holds</Table.Head><Table.Head>Status</Table.Head><Table.Head class="text-right">Labels</Table.Head><Table.Head></Table.Head></Table.Row></Table.Header>
      <Table.Body>
       {#each rows as r, i (r.key)}<Table.Row>
        <Table.Cell class="tabular-nums">{i + 1}</Table.Cell>
        <Table.Cell><div class="font-medium" translate="no">{r.name}</div><code class="label" translate="no">{code(r)}</code></Table.Cell>
        <Table.Cell class="tabular-nums">{r.touchBps ? percent(r.touchBps) : '—'}</Table.Cell>
        <Table.Cell class="text-right tabular-nums">{r.mode === 'weight' ? w(r.grossMg, unitOf(settings, r.metal), r.precision ?? prec) : '—'}</Table.Cell>
        <Table.Cell class="text-right tabular-nums">{r.mode === 'weight' && r.bagMg ? w(r.bagMg, unitOf(settings, r.metal), r.precision ?? prec) : '—'}</Table.Cell>
        <Table.Cell class="text-right font-medium tabular-nums">{r.mode === 'weight' ? w(r.netMg, unitOf(settings, r.metal), r.precision ?? prec) : '—'}</Table.Cell>
        <Table.Cell>{r.size || '—'}</Table.Cell>
        <Table.Cell>{r.mode === 'weight' ? 'Weighed' : r.mode === 'range' ? 'Weight range' : 'Code only'}</Table.Cell>
        <Table.Cell><div class="flex flex-wrap gap-1">
         {#if r.printed === 'yes'}<Badge class="bg-emerald-600 text-white hover:bg-emerald-600"><Check/>Printed</Badge>
         {:else if r.printed === 'busy'}<Badge variant="outline">Printing…</Badge>
         {:else if r.printed === 'failed'}<Badge variant="destructive">Not printed</Badge>
         {:else}<Badge variant="outline" class="text-muted-foreground">Not printed yet</Badge>{/if}
         {#if r.stocked}<Badge variant="secondary">In stock</Badge>{/if}
         {#if r.labelId}<Badge variant="outline" class="border-sky-300 text-sky-700">Saved</Badge>{/if}
        </div></Table.Cell>
        <Table.Cell class="text-right"><Input type="number" min="1" max="500" step="1" class="ml-auto h-8 w-16 text-right" aria-label={`Labels of row ${i + 1}`} bind:value={r.copies}/></Table.Cell>
        <Table.Cell class="whitespace-nowrap text-right">{#if !instantReason}<Button size="icon" variant="ghost" aria-label={`${r.printed === 'failed' ? 'Print again' : 'Instant print'} row ${i + 1}`} title={r.printed === 'failed' ? 'Print again' : 'Instant print'} disabled={busy || r.printed === 'busy'} onclick={() => run('instant', [r])}>{#if r.printed === 'failed'}<RotateCcw/>{:else}<Zap/>{/if}</Button>{/if}<Button size="icon" variant="ghost" aria-label={`Remove row ${i + 1}`} onclick={() => remove(r.key)}><Trash2/></Button></Table.Cell>
       </Table.Row>
       {:else}<Table.Row><Table.Cell colspan={11} class="py-6 text-center text-muted-foreground">No labels yet. {prefs.mode === 'weight' ? 'Put a piece on the scale, or type its weight, then Add to table.' : 'Pick a product, then Add to table.'}</Table.Cell></Table.Row>{/each}
      </Table.Body>
     </Table.Root>
    </div>
   </div>
  </div>
 </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={stockOpen}>
 <Dialog.Content class="max-h-[90vh] overflow-y-auto sm:max-w-2xl">
  <Dialog.Header>
   <Dialog.Title class="flex items-center gap-2"><PackagePlus class="size-5"/>Add to stock</Dialog.Title>
   <Dialog.Description>What the labels hold, by product and touch. Change the touch or weight if they differ, then add them to each product’s stock.</Dialog.Description>
  </Dialog.Header>
  <div class="grid gap-3">
   {#each stockRows as s, i (s.productId + ':' + i)}
    <div class="grid gap-3 rounded-lg border p-3 sm:grid-cols-[1fr_7rem_8rem_6rem] sm:items-end">
     <div class="min-w-0"><div class="truncate font-medium" translate="no">{s.name}</div><div class="label">{s.labels} label{s.labels === 1 ? '' : 's'} · {s.metal}</div></div>
     {#if !s.imit}<label class="field"><span class="label">Touch (%)</span><Input type="number" min="0.01" max="100" step="0.01" bind:value={s.touch}/></label>{:else}<div></div>{/if}
     <label class="field"><span class="label">Weight ({s.unit})</span><Input type="number" min="0" step={stepFor(s.precision)} bind:value={s.weight} placeholder={s.imit ? 'Optional' : 'Weight'}/></label>
     {#if s.imit}<label class="field"><span class="label">Pieces</span><Input type="number" min="0" step="1" bind:value={s.pieces}/></label>{:else}<div class="label pb-2 text-right tabular-nums">{s.pieces} pc{s.pieces === 1 ? '' : 's'}</div>{/if}
    </div>
   {/each}
   <div class="flex justify-end gap-2"><Button variant="ghost" onclick={() => stockOpen = false}>Cancel</Button><Button disabled={stocking || !stockRows.length} onclick={addStock}><PackagePlus data-icon="inline-start"/>{stocking ? 'Adding…' : 'Add to stock'}</Button></div>
  </div>
 </Dialog.Content>
</Dialog.Root>
