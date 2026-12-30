<script lang="ts">
 import { untrack } from 'svelte';
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { Search, Banknote, Eye, Phone, Printer, Store, Download, FileDown } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as Tabs from '$lib/components/ui/tabs';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import TableMenu from './TableMenu.svelte';
 import { recordMenu, confirmRemove } from '$lib/rowmenu';
 import { money, grams, dateLabel, isImitation, settingsOf, canWrite, today, type ERPRecord } from '$lib/types';
 import { pageMemory } from '$lib/router.svelte';
 import { shown as look } from '$lib/shown.svelte';
 import { downloading, saveFile, withPDF } from '$lib/waiting.svelte';
 // /retail (Sales → Retail invoices): walk-in counter sales, kept in their own table on the API (kind retail, codes RTL-…), apart from
 // customer invoices. A retail buyer is not part of the customer base: the bill holds the buyer's name, phone and city, and the Buyers tab
 // is made from the bills. A retail bill is paid at the counter or later, in part or in full; its payments stay on the bill.
 // The page reads one period at a time (all time to start): its sales, what came in over the counter by method, the best-selling
 // products and the sales day by day; what is still owed counts every bill, whatever its date.
 let { store }: { store: WorkspaceStore } = $props();
 let writable = $derived(canWrite(store.user?.role ?? '', 'retail'));
 let imit = $derived(isImitation(settingsOf(store.company), store.metal));
 type Paid = 'all' | 'unpaid' | 'part' | 'paid';
 const paidOf = (r: ERPRecord): Exclude<Paid, 'all'> => r.paidPaise >= r.amountPaise ? 'paid' : r.paidPaise > 0 ? 'part' : 'unpaid';
 const tabs: [Paid, string][] = [['unpaid', 'Not paid'], ['part', 'Part paid'], ['paid', 'Paid'], ['all', 'All']];
 // Come back to (Back), the page stands as it was left.
 const memory = pageMemory<{ view: string; tab: Paid; q: string; limit: number; sort: Sort; period: Period; from: string; to: string }>('retail'), was = memory.was;
 let view = $state(was?.view ?? 'bills'); let tab = $state<Paid>(was?.tab ?? 'unpaid'); let q = $state(was?.q ?? ''); let limit = $state(was?.limit ?? 50);
 type Sort = 'new' | 'old' | 'big' | 'due';
 let sort = $state<Sort>(was?.sort ?? 'new');

 // The period: today, the last 7 days, this or last month, this financial year (from 1 April), everything, or dates of your own.
 type Period = 'today' | 'week' | 'month' | 'last' | 'year' | 'all' | 'dates';
 const periods: [Period, string][] = [['today', 'Today'], ['week', '7 days'], ['month', 'This month'], ['last', 'Last month'], ['year', 'This year'], ['all', 'All'], ['dates', 'Dates']];
 let period = $state<Period>(was?.period ?? 'all'); let from = $state(was?.from ?? ''); let to = $state(was?.to ?? '');
 $effect(() => memory.keep({ view, tab, q, limit, sort, period, from, to }));
 const day = (d: Date) => d.toISOString().slice(0, 10);
 const shift = (iso: string, days: number) => day(new Date(Date.parse(`${iso}T12:00:00Z`) + days * 86400000));
 let range = $derived.by(() => {
  const t = today(), [y, m] = t.split('-').map(Number);
  switch (period) {
   case 'today': return { from: t, to: t };
   case 'week': return { from: shift(t, -6), to: t };
   case 'month': return { from: `${t.slice(0, 7)}-01`, to: t };
   case 'last': { const first = day(new Date(Date.UTC(y, m - 2, 1, 12))); return { from: first, to: shift(`${t.slice(0, 7)}-01`, -1) }; }
   case 'year': return { from: `${m >= 4 ? y : y - 1}-04-01`, to: t };
   case 'dates': return { from, to };
   default: return { from: '', to: '' };
  }
 });
 const inRange = (date: string) => (!range.from || date >= range.from) && (!range.to || date <= range.to);
 let periodLabel = $derived(period === 'all' ? 'all time' : range.from === range.to && range.from ? dateLabel(range.from) : `${range.from ? dateLabel(range.from) : 'the start'} – ${range.to ? dateLabel(range.to) : 'today'}`);

 // This metal's retail bills, and those of the period. App.svelte puts 'list' in lightPages and renders RetailPage
 // instead of Records.svelte, so this page asks the store for the retail list itself (once; deltas keep it current).
 let loadError = $state('');
 $effect(() => { if (store.user) untrack(() => void store.need(['retail']).then(() => { loadError = ''; }).catch(e => { loadError = (e as Error).message; toast.error(loadError); })); });
 let ready = $derived(store.has(['retail']) || !!loadError);
 let bills = $derived(store.view.filter(r => r.kind === 'retail'));
 let periodBills = $derived(bills.filter(r => inRange(r.date)));
 const words = () => q.trim().toLowerCase().split(/\s+/).filter(Boolean);
 const billText = (r: ERPRecord) => `${r.code ?? ''} ${r.name ?? ''} ${r.businessName ?? ''} ${(r.phones ?? []).join(' ')} ${r.city ?? ''} ${r.state ?? ''} ${(r.lines ?? []).map(l => l?.description ?? '').join(' ')}`.toLowerCase();
 const due = (r: ERPRecord) => Math.max(0, r.amountPaise - r.paidPaise);
 const netOf = (r: ERPRecord) => (r.lines ?? []).reduce((s, l) => s + (l?.netWeightMg || l?.weightMg || 0), 0);
 const sorters: Record<Sort, (a: ERPRecord, b: ERPRecord) => number> = { new: (a, b) => b.date.localeCompare(a.date) || b.code.localeCompare(a.code), old: (a, b) => a.date.localeCompare(b.date) || a.code.localeCompare(b.code), big: (a, b) => b.amountPaise - a.amountPaise, due: (a, b) => due(b) - due(a) };
 let found = $derived(periodBills.filter(r => words().every(w => billText(r).includes(w))));
 let shown = $derived((tab === 'all' ? found : found.filter(r => paidOf(r) === tab)).toSorted(sorters[sort]));
 const count = (t: Paid) => t === 'all' ? found.length : found.filter(r => paidOf(r) === t).length;

 // What came in over the counter in the period, by method, from the payments taken on every bill (a later payment of an old bill too).
 let pays = $derived((bills ?? []).flatMap(r => (r?.pays ?? []).filter(p => inRange(p.date))));
 let received = $derived(pays.reduce((s, p) => s + p.amountPaise, 0));
 let byMethod = $derived.by(() => { const m = new Map<string, number>(); for (const p of pays) for (const x of (p?.parts ?? [])) m.set(x.method || 'Cash', (m.get(x.method || 'Cash') ?? 0) + (x.amountPaise ?? 0)); const total = [...m.values()].reduce((s, v) => s + v, 0); return [...m].sort((a, b) => b[1] - a[1]).map(([method, paise]) => ({ method, paise, share: total ? paise / total : 0 })); });
 let returned = $derived(pays.reduce((s, p) => s + (p.returnPaise ?? 0), 0));
 let sales = $derived(periodBills.reduce((s, r) => s + r.amountPaise, 0));
 let owed = $derived(bills.filter(r => due(r) > 0));
 let tiles = $derived([
  ['Retail bills', String(periodBills.length), periodBills.length ? `Average ${money(Math.round(sales / periodBills.length))}` : 'None in this period'],
  ['Sales', money(sales), `${grams(periodBills.reduce((s, r) => s + netOf(r), 0))} · ${money(periodBills.reduce((s, r) => s + r.discountPaise, 0))} discount`],
  ['Received', money(received), `${pays.length} payment${pays.length === 1 ? '' : 's'} at the counter`],
  ['Still owed', money(owed.reduce((s, r) => s + due(r), 0)), `${owed.length} bill${owed.length === 1 ? '' : 's'}, any date`],
 ]);
 // The products sold most in the period, by amount.
 let topProducts = $derived.by(() => {
  const m = new Map<string, { name: string; mg: number; paise: number; bills: Set<string> }>();
  for (const r of periodBills) for (const l of (r.lines ?? [])) { const key = l.productId || l.description; const x = m.get(key) ?? { name: l.description, mg: 0, paise: 0, bills: new Set<string>() }; x.mg += l.netWeightMg || l.weightMg || 0; x.paise += l.amountPaise || 0; x.bills.add(r.id); m.set(key, x); }
  return [...m.values()].sort((a, b) => b.paise - a.paise).slice(0, 6);
 });
 // Sales by day (a period over two months goes by month): one bar each, from the baseline; hovering one names its day and amount.
 let trend = $derived.by(() => {
  if (!periodBills.length) return [];
  const first = range.from || periodBills.reduce((m, r) => r.date < m ? r.date : m, today()), last = range.to || today();
  const days = Math.round((Date.parse(last) - Date.parse(first)) / 86400000) + 1, monthly = days > 62;
  const keys: string[] = [];
  if (monthly) { for (let d = first.slice(0, 7); d <= last.slice(0, 7); d = day(new Date(Date.UTC(Number(d.slice(0, 4)), Number(d.slice(5, 7)), 1, 12))).slice(0, 7)) keys.push(d); }
  else for (let d = first; d <= last; d = shift(d, 1)) keys.push(d);
  const sums = new Map(keys.map(k => [k, { paise: 0, n: 0 }]));
  for (const r of periodBills) { const x = sums.get(monthly ? r.date.slice(0, 7) : r.date); if (x) { x.paise += r.amountPaise; x.n++; } }
  const top = Math.max(1, ...[...sums.values()].map(x => x.paise));
  return keys.map(k => ({ key: k, label: monthly ? new Intl.DateTimeFormat('en-IN', { month: 'short', year: '2-digit' }).format(new Date(`${k}-15T12:00:00`)) : dateLabel(k), ...sums.get(k)!, height: sums.get(k)!.paise / top }));
 });
 let trendMonthly = $derived(trend.length > 0 && trend[0].key.length === 7);
 let hover = $state(-1);
 const pill: Record<Exclude<Paid, 'all'>, [string, string]> = { unpaid: ['Not paid', 'bg-red-500/15 text-red-700'], part: ['Part paid', 'bg-amber-500/15 text-amber-700'], paid: ['Paid', 'bg-emerald-500/15 text-emerald-700'] };
 const items = (r: ERPRecord) => { const names = [...new Set((r.lines ?? []).map(l => l?.description ?? ''))]; return names.length > 2 ? `${names.slice(0, 2).join(', ')} +${names.length - 2}` : names.join(', '); };
 const methods = (r: ERPRecord) => [...new Set((r?.pays ?? []).flatMap(p => (p?.parts ?? []).map(x => x.method || 'Cash')))];
 // Buyers: the people on the bills (every date), one per name and first phone, with their bills, what they bought and what those still owe.
 type Buyer = { key: string; name: string; phone: string; city: string; state: string; bills: ERPRecord[]; bought: number; owes: number; last: string };
 let buyers = $derived.by(() => {
  const all = new Map<string, Buyer>();
  for (const r of (bills ?? [])) {
   const key = `${(r.name ?? '').toLowerCase()}|${(r.phones ?? []).join(',')}`;
   const b = all.get(key) ?? { key, name: r.name ?? '', phone: (r.phones ?? []).join(', '), city: r.city ?? '', state: r.state ?? '', bills: [], bought: 0, owes: 0, last: r.date ?? '' };
   b.bills.push(r); b.bought += r.amountPaise; b.owes += due(r); if (r.date > b.last) b.last = r.date;
   if (!b.state && r.state) b.state = r.state;
   all.set(key, b);
  }
  return [...all.values()].sort((a, b) => b.owes - a.owes || b.last.localeCompare(a.last));
 });
 let foundBuyers = $derived(buyers.filter(b => words().every(w => `${b.name} ${b.phone} ${b.city} ${b.state}`.toLowerCase().includes(w))));
 const findBuyer = (b: Buyer) => { view = 'bills'; tab = 'all'; period = 'all'; q = b.phone || b.name; limit = 50; };
 // The bills shown, as a spreadsheet (CSV) for the accountant.
 const exportCsv = () => downloading('csv:retail', async () => {
  // A name that starts like a formula is written as text, so opening the file runs nothing a buyer typed.
  const cell = (v: string | number) => { const s = (typeof v === 'string' && /^[=+@\-\t\r]/.test(v) ? "'" : '') + v; return /[",\n]/.test(s) ? `"${s.replaceAll('"', '""')}"` : s; };
  const rows = [['Bill', 'Date', 'Buyer', 'Phone', 'City', 'State', 'Items', 'Net weight (g)', 'Discount (₹)', 'Total (₹)', 'Paid (₹)', 'Due (₹)', 'Paid by', 'Status'],
   ...shown.map(r => [r.code, r.date, r.name, r.phones.join(' / '), r.city, r.state, items(r), (netOf(r) / 1000).toFixed(3), (r.discountPaise / 100).toFixed(2), (r.amountPaise / 100).toFixed(2), (Math.min(r.paidPaise, r.amountPaise) / 100).toFixed(2), (due(r) / 100).toFixed(2), methods(r).join(' + '), pill[paidOf(r)][0]])];
  saveFile(new Blob(['﻿' + rows.map(r => r.map(cell).join(',')).join('\r\n')], { type: 'text/csv;charset=utf-8' }), `Retail-bills-${store.metal}-${range.from || 'start'}-to-${range.to || today()}.csv`, `${shown.length} bill${shown.length === 1 ? '' : 's'} exported`);
 });
 let pdfOf = $state('');
 // Right-click a bill (long-press on a phone): View, Edit, Take payment, Print, Instant Print, PDF, Delete.
 const billMenu = (r: ERPRecord) => recordMenu(r, { company: store.company, papers: x => store.papers(x), metal: store.metal, writable, remove: confirmRemove(x => store.action(x, 'archive')) }, [writable && due(r) > 0 && { label: 'Take payment', icon: Banknote, href: `/retail/${r.id}?pay=1` }]);
 async function pdf(r: ERPRecord) { pdfOf = r.id; try { await withPDF(`pdf:${r.id}`, async m => { const { record, records } = await store.papers(r); await m.exportRecordPDF(record, store.company, records, store.metal); }); } catch (e) { toast.error((e as Error).message); } finally { pdfOf = ''; } }
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-start justify-between gap-3">
  <div><h2 class="flex items-center gap-2 text-2xl font-semibold tracking-tight"><Store class="size-5"/>Retail invoices</h2><p class="label">Walk-in {store.metal.toLowerCase()} sales in their own table, apart from customer invoices. The buyer is written on the bill, not added to Customers.</p></div>
  <div class="no-print flex flex-wrap gap-2">
   <Button variant="outline" disabled={!shown.length} onclick={exportCsv}><Download data-icon="inline-start"/>Export CSV</Button>
  </div>
 </div>
 {#if imit}<p class="label rounded-md border px-3 py-2">{store.metal} has no purity, so it has no retail invoices; bill it with a sales invoice.</p>{/if}
 {#if !ready}<p class="label rounded-lg border bg-white py-12 text-center">Loading retail invoices…</p>
 {:else if loadError && !bills.length}<p class="rounded-lg border border-destructive/40 bg-white px-4 py-10 text-center text-sm text-destructive">{loadError}</p>
 {:else}

 <div class="no-print flex flex-wrap items-center gap-2">
  <ToggleGroup.Root type="single" variant="outline" size="sm" class="no-scrollbar max-w-full flex-nowrap justify-start overflow-x-auto" value={period} onValueChange={v => { if (!v) return; period = v as typeof period; limit = 50; if (v === 'dates' && !from) { from = `${today().slice(0, 7)}-01`; to = today(); } }} aria-label="Period">{#each periods as [value, label] (value)}<ToggleGroup.Item {value} class="shrink-0">{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
  {#if period === 'dates'}<label class="flex items-center gap-1.5 text-sm"><span class="label">From</span><Input type="date" class="w-40" bind:value={from} max={to || undefined}/></label><label class="flex items-center gap-1.5 text-sm"><span class="label">to</span><Input type="date" class="w-40" bind:value={to} min={from || undefined}/></label>{/if}
  <span class="label">{periodLabel}</span>
 </div>

 <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
  {#each tiles as [label, big, small] (label)}<div class="rounded-lg border bg-white p-3 sm:p-4"><div class="label">{label}</div><div {@attach fit} class="mt-1 text-lg font-semibold tabular-nums sm:text-xl">{big}</div><div class="label truncate">{small}</div></div>{/each}
 </div>

 {#if periodBills.length}
  <div class="grid min-w-0 gap-3 lg:grid-cols-[minmax(0,1.4fr)_minmax(0,1fr)]">
   <section class="grid min-w-0 content-start gap-2 rounded-lg border bg-white p-3 sm:p-4" aria-label={`Sales by ${trendMonthly ? 'month' : 'day'}`}>
    <div class="flex items-baseline justify-between gap-2"><h3 class="font-semibold">Sales by {trendMonthly ? 'month' : 'day'}</h3><span class="label tabular-nums">{hover >= 0 && trend[hover] ? `${trend[hover].label}: ${money(trend[hover].paise)} · ${trend[hover].n} bill${trend[hover].n === 1 ? '' : 's'}` : `Best ${money(Math.max(...trend.map(t => t.paise)))}`}</span></div>
    <div class="flex h-36 items-end gap-0.5 border-b" role="list" onmouseleave={() => hover = -1}>
     {#each trend as t, i (t.key)}<div role="listitem" class="group flex h-full min-w-0 flex-1 cursor-default items-end" aria-label={`${t.label}: ${money(t.paise)}`} title={`${t.label}: ${money(t.paise)} · ${t.n} bill${t.n === 1 ? '' : 's'}`} onmouseenter={() => hover = i}>
      <div class={['w-full rounded-t-[4px] transition-colors', t.paise ? (hover === i ? 'bg-black' : 'bg-neutral-700') : 'bg-transparent']} style={`height: ${t.paise ? Math.max(3, t.height * 100) : 0}%`}></div>
     </div>{/each}
    </div>
    <div class="label flex justify-between tabular-nums"><span>{trend[0]?.label}</span><span>{trend.at(-1)?.label}</span></div>
   </section>
   <div class="grid min-w-0 content-start gap-3">
    <section class="grid gap-2 rounded-lg border bg-white p-3 sm:p-4" aria-label="Received by method">
     <h3 class="font-semibold">Received by method</h3>
     {#each byMethod as m (m.method)}<div class="grid gap-1"><div class="flex justify-between gap-2 text-sm"><span>{m.method}</span><span class="tabular-nums">{money(m.paise)} <span class="label">· {Math.round(m.share * 100)}%</span></span></div><div class="h-1.5 rounded-full bg-muted"><div class="h-full rounded-full bg-neutral-700" style={`width: ${Math.max(2, m.share * 100)}%`}></div></div></div>
     {:else}<p class="label">Nothing received in this period yet.</p>{/each}
     {#if returned}<p class="label">Change handed back: {money(returned)}</p>{/if}
    </section>
    <section class="grid gap-1 rounded-lg border bg-white p-3 sm:p-4" aria-label="Top products">
     <h3 class="mb-1 font-semibold">Top products</h3>
     {#each topProducts as p (p.name)}<div class="flex items-baseline justify-between gap-2 border-b border-dashed py-1 text-sm last:border-0"><span class="min-w-0 truncate">{p.name}<span class="label"> · {grams(p.mg)} · {p.bills.size} bill{p.bills.size === 1 ? '' : 's'}</span></span><span class="shrink-0 font-medium tabular-nums">{money(p.paise)}</span></div>{/each}
    </section>
   </div>
  </div>
 {/if}

 <Tabs.Root bind:value={view} class="grid gap-3">
  <Tabs.List variant="line" class="no-print no-scrollbar h-auto w-full justify-start gap-1 overflow-x-auto overflow-y-hidden border-b bg-transparent p-0" aria-label="Retail">
   {#each [['bills', `Bills (${periodBills.length})`], ['buyers', `Buyers (${buyers.length})`]] as [value, label] (value)}<Tabs.Trigger {value} class="flex-none shrink-0 px-3 py-2 text-sm font-medium">{label}</Tabs.Trigger>{/each}
  </Tabs.List>
  <div class="flex flex-wrap items-center gap-2">
   <div class="relative min-w-48 flex-1"><Search class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" type="search" aria-label="Search retail" placeholder={view === 'bills' ? 'Search bill, buyer, phone or product' : 'Search name, phone, city or state'} bind:value={q} oninput={() => limit = 50}/></div>
   {#if view === 'bills'}<Tabs.Root value={tab} onValueChange={v => { tab = v as Paid; limit = 50; }}><Tabs.List aria-label="Paid or not">{#each tabs as [value, label] (value)}<Tabs.Trigger {value}>{label} ({count(value)})</Tabs.Trigger>{/each}</Tabs.List></Tabs.Root>
    <NativeSelect class="w-auto" aria-label="Sort bills" bind:value={sort}><option value="new">Newest first</option><option value="old">Oldest first</option><option value="big">Biggest first</option><option value="due">Most owed first</option></NativeSelect>{/if}
  </div>

  <Tabs.Content value="bills">
   <!-- Wide screens: a table. Phones: one card a bill. Only the one that shows is made (shown.svelte.ts). -->
   <TableMenu rows={shown.slice(0, limit)} menu={billMenu}>
   {#if look.table}<div class="hidden overflow-x-auto rounded-md border bg-white px-2 md:block"><Table.Root class="data-table w-full"><thead><tr><th>Bill</th><th>Buyer</th><th>Items</th><th class="num">Total</th><th class="num">Paid</th><th class="num">Due</th><th>Status</th><th class="no-print text-right">Actions</th></tr></thead><tbody>
    {#each shown.slice(0, limit) as r, i (r.id)}{const p=$derived(paidOf(r))}
     <tr data-menu={i} class="hover:bg-muted/30">
      <td><a class="font-medium hover:underline" href={`/retail/${r.id}`}>{r.code}</a><span class="label block">{dateLabel(r.date)}</span></td>
      <td>{r.name || '—'}{#if r.phones?.length || r.city || r.state}<span class="label block">{[r.phones.join(', '), [r.city, r.state].filter(Boolean).join(', ')].filter(Boolean).join(' · ')}</span>{/if}</td>
      <td class="max-w-56"><span class="block truncate" title={r.lines.map(l => l.description).join(', ')}>{items(r) || '—'}</span><span class="label block">{r.lines.length} item{r.lines.length === 1 ? '' : 's'} · {grams(netOf(r))}</span></td>
      <td class="num">{money(r.amountPaise)}{#if r.discountPaise}<span class="label block">{money(r.discountPaise)} off</span>{/if}</td>
      <td class="num">{r.paidPaise ? money(Math.min(r.paidPaise, r.amountPaise)) : '—'}{#if methods(r).length}<span class="label block">{methods(r).join(' + ')}</span>{/if}</td>
      <td class={['num', due(r) > 0 && 'font-semibold text-red-700']}>{due(r) ? money(due(r)) : 'Nil'}</td>
      <td><span class={['rounded px-1.5 py-0.5 text-xs font-medium', pill[p][1]]}>{pill[p][0]}</span></td>
      <td class="no-print"><div class="flex items-center justify-end gap-1">
       {#if writable && due(r) > 0}<Button size="sm" href={`/retail/${r.id}?pay=1`}><Banknote data-icon="inline-start"/>Take payment</Button>{/if}
       {#if r.phones?.length}<Button size="icon-sm" variant="ghost" href={`tel:${r.phones[0].replace(/[^\d+]/g,'')}`} aria-label={`Call ${r.phones[0]}`} title={`Call ${r.phones.join(', ')}`}><Phone/></Button>{/if}
       <Button size="icon-sm" variant="ghost" href={`/retail/${r.id}`} aria-label={`Open ${r.code}`} title="Open"><Eye/></Button>
       <Button size="icon-sm" variant="ghost" href={`/retail/${r.id}?print=1`} aria-label={`Print ${r.code}`} title="Print"><Printer/></Button>
       <Button size="icon-sm" variant="ghost" aria-label={`Download the PDF of ${r.code}`} title="Download PDF" disabled={pdfOf === r.id} onclick={() => pdf(r)}><FileDown/></Button>
      </div></td>
     </tr>
    {:else}<tr><td colspan="8" class="label py-10 text-center">{bills.length ? (periodBills.length ? 'No retail bills match.' : `No retail bills in ${periodLabel}. Choose another period.`) : 'No retail bills yet.'}</td></tr>{/each}
   </tbody>{#if shown.length > 1}<tfoot><tr class="font-semibold"><td colspan="3">{shown.length} bills</td><td class="num">{money(shown.reduce((s, r) => s + r.amountPaise, 0))}</td><td class="num">{money(shown.reduce((s, r) => s + Math.min(r.paidPaise, r.amountPaise), 0))}</td><td class="num text-red-700">{money(shown.reduce((s, r) => s + due(r), 0))}</td><td colspan="2"></td></tr></tfoot>{/if}</Table.Root></div>{/if}
   {#if look.cards}<ul class="grid gap-2 md:hidden">
    {#each shown.slice(0, limit) as r, i (r.id)}{const p=$derived(paidOf(r))}
     <li data-menu={i} class="rounded-lg border bg-white p-3">
      <a href={`/retail/${r.id}`} class="flex items-start justify-between gap-3">
       <span class="min-w-0"><span class="block font-medium">{r.name || '—'}</span><span class="label block truncate">{r.code} · {dateLabel(r.date)}{r.phones?.length ? ` · ${r.phones.join(', ')}` : ''}</span><span class="label block truncate">{items(r)} · {grams(netOf(r))}</span></span>
       <span class="shrink-0 text-right"><span class="block font-semibold tabular-nums">{money(r.amountPaise)}</span>{#if due(r) > 0}<span class="block text-xs font-medium text-red-700 tabular-nums">{money(due(r))} due</span>{/if}</span>
      </a>
      <div class="mt-2 flex items-center justify-between gap-2">
       <span class={['rounded px-1.5 py-0.5 text-xs font-medium', pill[p][1]]}>{pill[p][0]}</span>
       <span class="flex gap-1">{#if writable && due(r) > 0}<Button size="sm" href={`/retail/${r.id}?pay=1`}><Banknote data-icon="inline-start"/>Take payment</Button>{/if}{#if r.phones?.length}<Button size="icon-sm" variant="ghost" href={`tel:${r.phones[0].replace(/[^\d+]/g,'')}`} aria-label={`Call ${r.phones[0]}`}><Phone/></Button>{/if}<Button size="icon-sm" variant="ghost" href={`/retail/${r.id}?print=1`} aria-label={`Print ${r.code}`}><Printer/></Button></span>
      </div>
     </li>
    {:else}<li class="label rounded-lg border py-10 text-center">{bills.length ? (periodBills.length ? 'No retail bills match.' : `No retail bills in ${periodLabel}.`) : 'No retail bills yet.'}</li>{/each}
   </ul>{/if}
   </TableMenu>
   {#if shown.length > limit}<div class="mt-3 flex justify-center"><Button variant="outline" onclick={() => limit += 50}>Show {Math.min(50, shown.length - limit)} more of {shown.length - limit}</Button></div>{/if}
  </Tabs.Content>

  <Tabs.Content value="buyers">
   <div class="overflow-x-auto rounded-md border bg-white px-2"><Table.Root class="data-table w-full"><thead><tr><th>Buyer</th><th class="num">Bills</th><th class="num">Bought</th><th class="num">Owes</th><th>Last bill</th></tr></thead><tbody>
    {#each foundBuyers.slice(0, limit) as b (b.key)}
     <tr class="cursor-pointer hover:bg-muted/40" onclick={() => findBuyer(b)}>
      <td><Button variant="link" class="h-auto p-0 text-left font-medium text-foreground" onclick={e => { e.stopPropagation(); findBuyer(b); }}>{b.name}</Button><span class="label block">{[b.phone, [b.city, b.state].filter(Boolean).join(', ')].filter(Boolean).join(' · ') || '—'}</span></td>
      <td class="num">{b.bills.length}</td>
      <td class="num">{money(b.bought)}</td>
      <td class={['num', b.owes > 0 && 'font-semibold text-red-700']}>{b.owes ? money(b.owes) : 'Nil'}</td>
      <td class="whitespace-nowrap">{dateLabel(b.last)}</td>
     </tr>
    {:else}<tr><td colspan="5" class="label py-10 text-center">{buyers.length ? 'No buyers match.' : 'No retail buyers yet. Each retail bill names its buyer.'}</td></tr>{/each}
   </tbody></Table.Root></div>
   {#if foundBuyers.length > limit}<div class="mt-3 flex justify-center"><Button variant="outline" onclick={() => limit += 50}>Show more</Button></div>{/if}
  </Tabs.Content>
 </Tabs.Root>
 {/if}
</div>
