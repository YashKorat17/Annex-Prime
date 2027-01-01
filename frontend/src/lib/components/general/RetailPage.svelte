<script lang="ts">
 import { untrack } from 'svelte';
 import { fit } from '$lib/fit';
 import { Answer, everyRow } from '$lib/listpages.svelte';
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
 // products and the sales day by day; what is still owed counts every bill, whatever its date. The server works all of it out and
 // sends the rows that show, fifty more at a time (retail_page.rs).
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
 let periodLabel = $derived(period === 'all' ? 'all time' : range.from === range.to && range.from ? dateLabel(range.from) : `${range.from ? dateLabel(range.from) : 'the start'} – ${range.to ? dateLabel(range.to) : 'today'}`);

 // The bills of this metal that the period, the tab and the search leave, and what the page shows over them. Asked again after every
 // change here or elsewhere (store.view moves with each).
 const who = () => `${store.company.id}/${store.user?.id ?? ''}`;
 const answer = new Answer(); let reply = $derived(answer.reply); let side = $derived(reply?.retail); let shown = $derived(reply?.data ?? []); let total = $derived(reply?.total ?? 0);
 const asked = () => { const p = new URLSearchParams({ metal: store.metal, page: '1', limit: String(limit), filter: 'all', paid: tab, sort }); if (range.from) p.set('from', range.from); if (range.to) p.set('to', range.to); if (q.trim()) p.set('q', q.trim()); return p; };
 $effect(() => answer.ask(who(), `retail?${asked()}`, store.view, q.trim() ? 250 : 0));
 const due = (r: ERPRecord) => Math.max(0, r.amountPaise - r.paidPaise);
 const netOf = (r: ERPRecord) => (r.lines ?? []).reduce((s, l) => s + (l?.netWeightMg || l?.weightMg || 0), 0);
 // What came in over the counter in the period, by method, from the payments taken on every bill (a later payment of an old bill too).
 let byMethod = $derived.by(() => { const all = side?.received.methods ?? [], sum = all.reduce((s, m) => s + m.paise, 0); return all.map(m => ({ ...m, share: sum ? m.paise / sum : 0 })); });
 let tiles = $derived(side ? [
  ['Retail bills', String(side.period.count), side.period.count ? `Average ${money(Math.round(side.period.salesPaise / side.period.count))}` : 'None in this period'],
  ['Sales', money(side.period.salesPaise), `${grams(side.period.weightMg)} · ${money(side.period.discountPaise)} discount`],
  ['Received', money(side.received.paise), `${side.received.count} payment${side.received.count === 1 ? '' : 's'} at the counter`],
  ['Still owed', money(side.owed.duePaise), `${side.owed.count} bill${side.owed.count === 1 ? '' : 's'}, any date`],
 ] : []);
 // Sales by day (a period over two months goes by month): one bar each, from the baseline; hovering one names its day and amount.
 // The server sends the days or months that have bills; the ones between are drawn empty.
 let trend = $derived.by(() => {
  if (!side?.trend) return [];
  const { first, last, monthly } = side.trend, keys: string[] = [];
  if (monthly) { for (let d = first.slice(0, 7); d <= last.slice(0, 7); d = day(new Date(Date.UTC(Number(d.slice(0, 4)), Number(d.slice(5, 7)), 1, 12))).slice(0, 7)) keys.push(d); }
  else for (let d = first; d <= last; d = shift(d, 1)) keys.push(d);
  const sums = new Map(keys.map(k => [k, { paise: 0, n: 0 }]));
  for (const [k, paise, n] of side.trend.sums) if (sums.has(k)) sums.set(k, { paise, n });
  const top = Math.max(1, ...[...sums.values()].map(x => x.paise));
  return keys.map(k => ({ key: k, label: monthly ? new Intl.DateTimeFormat('en-IN', { month: 'short', year: '2-digit' }).format(new Date(`${k}-15T12:00:00`)) : dateLabel(k), ...sums.get(k)!, height: sums.get(k)!.paise / top }));
 });
 let trendMonthly = $derived(trend.length > 0 && trend[0].key.length === 7);
 let hover = $state(-1);
 const pill: Record<Exclude<Paid, 'all'>, [string, string]> = { unpaid: ['Not paid', 'bg-red-500/15 text-red-700'], part: ['Part paid', 'bg-amber-500/15 text-amber-700'], paid: ['Paid', 'bg-emerald-500/15 text-emerald-700'] };
 const items = (r: ERPRecord) => { const names = [...new Set((r.lines ?? []).map(l => l?.description ?? ''))]; return names.length > 2 ? `${names.slice(0, 2).join(', ')} +${names.length - 2}` : names.join(', '); };
 const methods = (r: ERPRecord) => [...new Set((r?.pays ?? []).flatMap(p => (p?.parts ?? []).map(x => x.method || 'Cash')))];
 // Buyers: the people on the bills (every date), one per name and phones, with their bills, what they bought and what those still owe;
 // asked for while their tab shows.
 interface Buyer { name: string; phones: string[]; city: string; state: string; bills: number; boughtPaise: number; owesPaise: number; last: string }
 const people = new Answer<{ data: Buyer[]; total: number }>(r => r); let buyers = $derived(people.reply?.data ?? []);
 const askedPeople = () => `retail/shoppers?${new URLSearchParams({ metal: store.metal, limit: String(limit), ...(q.trim() ? { q: q.trim() } : {}) })}`;
 $effect(() => { if (view === 'buyers') return people.ask(who(), askedPeople(), store.view, q.trim() ? 250 : 0); });
 const findBuyer = (b: Buyer) => { view = 'bills'; tab = 'all'; period = 'all'; q = b.phones.join(' ') || b.name; limit = 50; };
 // The bills shown, as a spreadsheet (CSV) for the accountant.
 const exportCsv = () => downloading('csv:retail', async () => {
  const all = await everyRow('retail', asked()).catch(e => { toast.error((e as Error).message); return null; });
  if (!all) return;
  // A name that starts like a formula is written as text, so opening the file runs nothing a buyer typed.
  const cell = (v: string | number) => { const s = (typeof v === 'string' && /^[=+@\-\t\r]/.test(v) ? "'" : '') + v; return /[",\n]/.test(s) ? `"${s.replaceAll('"', '""')}"` : s; };
  const rows = [['Bill', 'Date', 'Buyer', 'Phone', 'City', 'State', 'Items', 'Net weight (g)', 'Discount (₹)', 'Total (₹)', 'Paid (₹)', 'Due (₹)', 'Paid by', 'Status'],
   ...all.map(r => [r.code, r.date, r.name, r.phones.join(' / '), r.city, r.state, items(r), (netOf(r) / 1000).toFixed(3), (r.discountPaise / 100).toFixed(2), (r.amountPaise / 100).toFixed(2), (Math.min(r.paidPaise, r.amountPaise) / 100).toFixed(2), (due(r) / 100).toFixed(2), methods(r).join(' + '), pill[paidOf(r)][0]])];
  saveFile(new Blob(['﻿' + rows.map(r => r.map(cell).join(',')).join('\r\n')], { type: 'text/csv;charset=utf-8' }), `Retail-bills-${store.metal}-${range.from || 'start'}-to-${range.to || today()}.csv`, `${all.length} bill${all.length === 1 ? '' : 's'} exported`);
 });
 let pdfOf = $state('');
 // Right-click a bill (long-press on a phone): View, Edit, Take payment, Print, Instant Print, PDF, Delete.
 const billMenu = (r: ERPRecord) => recordMenu(r, { company: store.company, papers: x => store.papers(x), metal: store.metal, writable, remove: confirmRemove(x => store.action(x, 'archive')) }, [writable && due(r) > 0 && { label: 'Take payment', icon: Banknote, href: `/retail/${r.id}?pay=1` }]);
 // The answers last read of this very page are drawn with the first paint; the effects above ask whether anything changed.
 untrack(() => { answer.held(who(), `retail?${asked()}`); people.held(who(), askedPeople()); });
 async function pdf(r: ERPRecord) { pdfOf = r.id; try { await withPDF(`pdf:${r.id}`, async m => { const { record, records } = await store.papers(r); await m.exportRecordPDF(record, store.company, records, store.metal); }); } catch (e) { toast.error((e as Error).message); } finally { pdfOf = ''; } }
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-start justify-between gap-3">
  <div><h2 class="flex items-center gap-2 text-2xl font-semibold tracking-tight"><Store class="size-5"/>Retail invoices</h2><p class="label">Walk-in {store.metal.toLowerCase()} sales in their own table, apart from customer invoices. The buyer is written on the bill, not added to Customers.</p></div>
  <div class="no-print flex flex-wrap gap-2">
   <Button variant="outline" disabled={!total} onclick={exportCsv}><Download data-icon="inline-start"/>Export CSV</Button>
  </div>
 </div>
 {#if imit}<p class="label rounded-md border px-3 py-2">{store.metal} has no purity, so it has no retail invoices; bill it with a sales invoice.</p>{/if}
 {#if !reply || !side}{#if answer.error}<p class="rounded-lg border border-destructive/40 bg-white px-4 py-10 text-center text-sm text-destructive">{answer.error}</p>{:else}<p class="label rounded-lg border bg-white py-12 text-center">Loading retail invoices…</p>{/if}
 {:else}

 <div class="no-print flex flex-wrap items-center gap-2">
  <ToggleGroup.Root type="single" variant="outline" size="sm" class="no-scrollbar max-w-full flex-nowrap justify-start overflow-x-auto" value={period} onValueChange={v => { if (!v) return; period = v as typeof period; limit = 50; if (v === 'dates' && !from) { from = `${today().slice(0, 7)}-01`; to = today(); } }} aria-label="Period">{#each periods as [value, label] (value)}<ToggleGroup.Item {value} class="shrink-0">{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
  {#if period === 'dates'}<label class="flex items-center gap-1.5 text-sm"><span class="label">From</span><Input type="date" class="w-40" bind:value={from} max={to || undefined}/></label><label class="flex items-center gap-1.5 text-sm"><span class="label">to</span><Input type="date" class="w-40" bind:value={to} min={from || undefined}/></label>{/if}
  <span class="label">{periodLabel}</span>
 </div>

 <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
  {#each tiles as [label, big, small] (label)}<div class="rounded-lg border bg-white p-3 sm:p-4"><div class="label">{label}</div><div {@attach fit} class="mt-1 text-lg font-semibold tabular-nums sm:text-xl">{big}</div><div class="label truncate">{small}</div></div>{/each}
 </div>

 {#if side.period.count}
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
     {#if side.received.backPaise}<p class="label">Change handed back: {money(side.received.backPaise)}</p>{/if}
    </section>
    <section class="grid gap-1 rounded-lg border bg-white p-3 sm:p-4" aria-label="Top products">
     <h3 class="mb-1 font-semibold">Top products</h3>
     {#each side.top as p, i (i)}<div class="flex items-baseline justify-between gap-2 border-b border-dashed py-1 text-sm last:border-0"><span class="min-w-0 truncate">{p.name}<span class="label"> · {grams(p.weightMg)} · {p.bills} bill{p.bills === 1 ? '' : 's'}</span></span><span class="shrink-0 font-medium tabular-nums">{money(p.paise)}</span></div>{/each}
    </section>
   </div>
  </div>
 {/if}

 <Tabs.Root bind:value={view} class="grid gap-3">
  <Tabs.List variant="line" class="no-print no-scrollbar h-auto w-full justify-start gap-1 overflow-x-auto overflow-y-hidden border-b bg-transparent p-0" aria-label="Retail">
   {#each [['bills', `Bills (${side.period.count})`], ['buyers', `Buyers (${side.buyers})`]] as [value, label] (value)}<Tabs.Trigger {value} class="flex-none shrink-0 px-3 py-2 text-sm font-medium">{label}</Tabs.Trigger>{/each}
  </Tabs.List>
  <div class="flex flex-wrap items-center gap-2">
   <div class="relative min-w-48 flex-1"><Search class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" type="search" aria-label="Search retail" placeholder={view === 'bills' ? 'Search bill, buyer, phone or product' : 'Search name, phone, city or state'} bind:value={q} oninput={() => limit = 50}/></div>
   {#if view === 'bills'}<Tabs.Root value={tab} onValueChange={v => { tab = v as Paid; limit = 50; }}><Tabs.List aria-label="Paid or not">{#each tabs as [value, label] (value)}<Tabs.Trigger {value}>{label} ({reply.counts[value] ?? 0})</Tabs.Trigger>{/each}</Tabs.List></Tabs.Root>
    <NativeSelect class="w-auto" aria-label="Sort bills" bind:value={sort}><option value="new">Newest first</option><option value="old">Oldest first</option><option value="big">Biggest first</option><option value="due">Most owed first</option></NativeSelect>{/if}
  </div>

  <Tabs.Content value="bills">
   <!-- Wide screens: a table. Phones: one card a bill. Only the one that shows is made (shown.svelte.ts). -->
   <TableMenu rows={shown} menu={billMenu}>
   {#if look.table}<div class="hidden overflow-x-auto rounded-md border bg-white px-2 md:block"><Table.Root class="data-table w-full"><thead><tr><th>Bill</th><th>Buyer</th><th>Items</th><th class="num">Total</th><th class="num">Paid</th><th class="num">Due</th><th>Status</th><th class="no-print text-right">Actions</th></tr></thead><tbody>
    {#each shown as r, i (r.id)}{const p=$derived(paidOf(r))}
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
    {:else}<tr><td colspan="8" class="label py-10 text-center">{side.bills ? (side.period.count ? 'No retail bills match.' : `No retail bills in ${periodLabel}. Choose another period.`) : 'No retail bills yet.'}</td></tr>{/each}
   </tbody>{#if total > 1}<tfoot><tr class="font-semibold"><td colspan="3">{total} bills</td><td class="num">{money(side.listed.amountPaise)}</td><td class="num">{money(side.listed.paidPaise)}</td><td class="num text-red-700">{money(side.listed.duePaise)}</td><td colspan="2"></td></tr></tfoot>{/if}</Table.Root></div>{/if}
   {#if look.cards}<ul class="grid gap-2 md:hidden">
    {#each shown as r, i (r.id)}{const p=$derived(paidOf(r))}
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
    {:else}<li class="label rounded-lg border py-10 text-center">{side.bills ? (side.period.count ? 'No retail bills match.' : `No retail bills in ${periodLabel}.`) : 'No retail bills yet.'}</li>{/each}
   </ul>{/if}
   </TableMenu>
   {#if total > shown.length}<div class="mt-3 flex justify-center"><Button variant="outline" onclick={() => limit = shown.length + 50}>Show {Math.min(50, total - shown.length)} more of {total - shown.length}</Button></div>{/if}
  </Tabs.Content>

  <Tabs.Content value="buyers">
   <div class="overflow-x-auto rounded-md border bg-white px-2"><Table.Root class="data-table w-full"><thead><tr><th>Buyer</th><th class="num">Bills</th><th class="num">Bought</th><th class="num">Owes</th><th>Last bill</th></tr></thead><tbody>
    {#each buyers as b, i (i)}
     <tr class="cursor-pointer hover:bg-muted/40" onclick={() => findBuyer(b)}>
      <td><Button variant="link" class="h-auto p-0 text-left font-medium text-foreground" onclick={e => { e.stopPropagation(); findBuyer(b); }}>{b.name}</Button><span class="label block">{[b.phones.join(', '), [b.city, b.state].filter(Boolean).join(', ')].filter(Boolean).join(' · ') || '—'}</span></td>
      <td class="num">{b.bills}</td>
      <td class="num">{money(b.boughtPaise)}</td>
      <td class={['num', b.owesPaise > 0 && 'font-semibold text-red-700']}>{b.owesPaise ? money(b.owesPaise) : 'Nil'}</td>
      <td class="whitespace-nowrap">{dateLabel(b.last)}</td>
     </tr>
    {:else}<tr><td colspan="5" class="label py-10 text-center">{!people.reply ? people.error || 'Loading…' : side.buyers ? 'No buyers match.' : 'No retail buyers yet. Each retail bill names its buyer.'}</td></tr>{/each}
   </tbody></Table.Root></div>
   {#if (people.reply?.total ?? 0) > buyers.length}<div class="mt-3 flex justify-center"><Button variant="outline" onclick={() => limit = buyers.length + 50}>Show more</Button></div>{/if}
  </Tabs.Content>
 </Tabs.Root>
 {/if}
</div>
