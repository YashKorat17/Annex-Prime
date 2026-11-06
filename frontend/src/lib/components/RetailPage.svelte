<script lang="ts">
 import { Tabs } from 'bits-ui';
 import { Search, Banknote, Eye, Printer, Store } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { money, dateLabel, isImitation, settingsOf, canWrite, type ERPRecord } from '$lib/types';
 // /retail (Sales → Retail invoices): walk-in counter sales, kept in their own table on the API (kind retail, codes RTL-…), apart from
 // customer invoices. A retail buyer is not part of the customer base: the bill holds the buyer's name, phone and city, and the Buyers tab
 // is made from the bills. A retail bill is paid at the counter or later, in part or in full; its payments stay on the bill, so the table
 // shows what each still owes and takes its payment.
 let { store }: { store: WorkspaceStore } = $props();
 let writable = $derived(canWrite(store.user?.role ?? '', 'retail'));
 let imit = $derived(isImitation(settingsOf(store.company), store.metal));
 type Paid = 'all' | 'unpaid' | 'part' | 'paid';
 const paidOf = (r: ERPRecord): Exclude<Paid, 'all'> => r.paidPaise >= r.amountPaise ? 'paid' : r.paidPaise > 0 ? 'part' : 'unpaid';
 const tabs: [Paid, string][] = [['all', 'All'], ['unpaid', 'Not paid'], ['part', 'Part paid'], ['paid', 'Paid']];
 let view = $state('bills'); let tab = $state<Paid>('all'); let q = $state(''); let limit = $state(50);
 // This metal's retail bills, newest first.
 let bills = $derived(store.view.filter(r => r.kind === 'retail').sort((a, b) => b.date.localeCompare(a.date) || b.createdAt.localeCompare(a.createdAt)));
 const words = () => q.trim().toLowerCase().split(/\s+/).filter(Boolean);
 const billText = (r: ERPRecord) => `${r.code} ${r.name} ${r.businessName} ${r.phones.join(' ')} ${r.city} ${r.lines.map(l => l.description).join(' ')}`.toLowerCase();
 let found = $derived(bills.filter(r => words().every(w => billText(r).includes(w))));
 let shown = $derived(tab === 'all' ? found : found.filter(r => paidOf(r) === tab));
 const count = (t: Paid) => t === 'all' ? found.length : found.filter(r => paidOf(r) === t).length;
 const due = (r: ERPRecord) => Math.max(0, r.amountPaise - r.paidPaise);
 let tiles = $derived([
  ['Retail bills', String(bills.length), `${bills.filter(r => paidOf(r) === 'paid').length} paid in full`],
  ['Sales', money(bills.reduce((s, r) => s + r.amountPaise, 0)), 'With tax, after discounts'],
  ['Received', money(bills.reduce((s, r) => s + Math.min(r.paidPaise, r.amountPaise), 0)), 'Taken on the bills'],
  ['Not yet paid', money(bills.reduce((s, r) => s + due(r), 0)), `${bills.filter(r => due(r) > 0).length} bill${bills.filter(r => due(r) > 0).length === 1 ? '' : 's'} owe something`],
 ]);
 const pill: Record<Exclude<Paid, 'all'>, [string, string]> = { unpaid: ['Not paid', 'bg-red-500/15 text-red-700'], part: ['Part paid', 'bg-amber-500/15 text-amber-700'], paid: ['Paid', 'bg-emerald-500/15 text-emerald-700'] };
 // Buyers: the people on the bills, one per name and first phone, with their bills and what those still owe.
 type Buyer = { key: string; name: string; phone: string; city: string; bills: ERPRecord[]; owes: number; last: string };
 let buyers = $derived.by(() => {
  const all = new Map<string, Buyer>();
  for (const r of bills) {
   const key = `${r.name.toLowerCase()}|${r.phones[0] ?? ''}`;
   const b = all.get(key) ?? { key, name: r.name, phone: r.phones[0] ?? '', city: r.city, bills: [], owes: 0, last: r.date };
   b.bills.push(r); b.owes += due(r); if (r.date > b.last) b.last = r.date;
   all.set(key, b);
  }
  return [...all.values()].sort((a, b) => b.owes - a.owes || b.last.localeCompare(a.last));
 });
 let foundBuyers = $derived(buyers.filter(b => words().every(w => `${b.name} ${b.phone} ${b.city}`.toLowerCase().includes(w))));
 const findBuyer = (b: Buyer) => { view = 'bills'; tab = 'all'; q = b.phone || b.name; limit = 50; };
</script>

<div class="grid gap-4">
 <div>
  <div><h2 class="flex items-center gap-2 text-xl font-semibold"><Store class="size-5"/>Retail invoices</h2><p class="label">Walk-in {store.metal.toLowerCase()} sales in their own table, apart from customer invoices. The buyer is written on the bill, not added to Customers.</p></div>
 </div>
 {#if imit}<p class="label rounded-md border px-3 py-2">{store.metal} has no touch, so it has no retail invoices; bill it with a sales invoice.</p>{/if}

 <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
  {#each tiles as [label, big, small] (label)}<div class="rounded-lg border bg-white p-3 sm:p-4"><div class="label">{label}</div><div class="mt-1 text-lg font-semibold tabular-nums sm:text-xl">{big}</div><div class="label">{small}</div></div>{/each}
 </div>

 <Tabs.Root bind:value={view} class="grid gap-3">
  <Tabs.List class="no-print flex gap-1 overflow-x-auto overflow-y-hidden border-b" aria-label="Retail">
   {#each [['bills', `Bills (${bills.length})`], ['buyers', `Buyers (${buyers.length})`]] as [value, label] (value)}<Tabs.Trigger {value} class="-mb-px shrink-0 border-b-2 border-transparent px-3 py-2 text-sm font-medium text-muted-foreground hover:text-black data-[state=active]:border-black data-[state=active]:text-black">{label}</Tabs.Trigger>{/each}
  </Tabs.List>
  <div class="flex flex-wrap items-center gap-2">
   <div class="relative min-w-48 flex-1"><Search class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" type="search" aria-label="Search retail" placeholder={view === 'bills' ? 'Search bill, buyer, phone or product' : 'Search name, phone or city'} bind:value={q} oninput={() => limit = 50}/></div>
   {#if view === 'bills'}<div class="no-scrollbar flex max-w-full overflow-x-auto rounded-lg border p-0.5" role="tablist" aria-label="Paid or not">{#each tabs as [value, label] (value)}<button type="button" role="tab" aria-selected={tab === value} class={['shrink-0 rounded-md px-2.5 py-1 text-sm font-medium', tab === value ? 'bg-black text-white' : 'text-muted-foreground hover:bg-muted hover:text-black']} onclick={() => { tab = value; limit = 50; }}>{label} ({count(value)})</button>{/each}</div>{/if}
  </div>

  <Tabs.Content value="bills">
   <!-- Wide screens: a table. Phones: one card a bill. -->
   <div class="hidden overflow-x-auto rounded-md border bg-white px-2 md:block"><table class="data-table w-full"><thead><tr><th>Bill</th><th>Buyer</th><th class="num">Total</th><th class="num">Paid</th><th class="num">Due</th><th>Status</th><th class="no-print text-right">Actions</th></tr></thead><tbody>
    {#each shown.slice(0, limit) as r (r.id)}{@const p=paidOf(r)}
     <tr class="hover:bg-muted/30">
      <td><a class="font-medium hover:underline" href={`/retail/${r.id}`}>{r.code}</a><span class="label block">{dateLabel(r.date)} · {r.lines.length} item{r.lines.length === 1 ? '' : 's'}</span></td>
      <td>{r.name || '—'}{#if r.phones[0] || r.city}<span class="label block">{[r.phones[0], r.city].filter(Boolean).join(' · ')}</span>{/if}</td>
      <td class="num">{money(r.amountPaise)}</td>
      <td class="num">{r.paidPaise ? money(Math.min(r.paidPaise, r.amountPaise)) : '—'}</td>
      <td class={['num', due(r) > 0 && 'font-semibold text-red-700']}>{due(r) ? money(due(r)) : 'Nil'}</td>
      <td><span class={['rounded px-1.5 py-0.5 text-xs font-medium', pill[p][1]]}>{pill[p][0]}</span></td>
      <td class="no-print"><div class="flex items-center justify-end gap-1">
       {#if writable && due(r) > 0}<Button size="sm" href={`/retail/${r.id}?pay=1`}><Banknote data-icon="inline-start"/>Take payment</Button>{/if}
       <Button size="icon-sm" variant="ghost" href={`/retail/${r.id}`} aria-label={`Open ${r.code}`}><Eye/></Button>
       <Button size="icon-sm" variant="ghost" href={`/retail/${r.id}?print=1`} aria-label={`Print ${r.code}`}><Printer/></Button>
      </div></td>
     </tr>
    {:else}<tr><td colspan="7" class="label py-10 text-center">{bills.length ? 'No retail bills match.' : 'No retail bills yet.'}</td></tr>{/each}
   </tbody></table></div>
   <ul class="grid gap-2 md:hidden">
    {#each shown.slice(0, limit) as r (r.id)}{@const p=paidOf(r)}
     <li class="rounded-lg border bg-white p-3">
      <a href={`/retail/${r.id}`} class="flex items-start justify-between gap-3">
       <span class="min-w-0"><span class="block font-medium">{r.name || '—'}</span><span class="label block truncate">{r.code} · {dateLabel(r.date)}{r.phones[0] ? ` · ${r.phones[0]}` : ''}</span></span>
       <span class="shrink-0 text-right"><span class="block font-semibold tabular-nums">{money(r.amountPaise)}</span>{#if due(r) > 0}<span class="block text-xs font-medium text-red-700 tabular-nums">{money(due(r))} due</span>{/if}</span>
      </a>
      <div class="mt-2 flex items-center justify-between gap-2">
       <span class={['rounded px-1.5 py-0.5 text-xs font-medium', pill[p][1]]}>{pill[p][0]}</span>
       {#if writable && due(r) > 0}<Button size="sm" href={`/retail/${r.id}?pay=1`}><Banknote data-icon="inline-start"/>Take payment</Button>{/if}
      </div>
     </li>
    {:else}<li class="label rounded-lg border py-10 text-center">{bills.length ? 'No retail bills match.' : 'No retail bills yet.'}</li>{/each}
   </ul>
   {#if shown.length > limit}<div class="mt-3 flex justify-center"><Button variant="outline" onclick={() => limit += 50}>Show {Math.min(50, shown.length - limit)} more of {shown.length - limit}</Button></div>{/if}
  </Tabs.Content>

  <Tabs.Content value="buyers">
   <ul class="divide-y rounded-lg border bg-white">
    {#each foundBuyers.slice(0, limit) as b (b.key)}
     <li><button type="button" class="flex w-full flex-wrap items-center gap-3 p-3 text-left hover:bg-muted/40" onclick={() => findBuyer(b)}>
      <span class="min-w-0 flex-1"><span class="block font-medium">{b.name}</span><span class="label block truncate">{[b.phone, b.city, `${b.bills.length} bill${b.bills.length === 1 ? '' : 's'}`, `last ${dateLabel(b.last)}`].filter(Boolean).join(' · ')}</span></span>
      <span class={['text-right tabular-nums', b.owes > 0 && 'font-semibold text-red-700']}>{b.owes ? `${money(b.owes)} due` : 'Nothing due'}</span>
     </button></li>
    {:else}<li class="label px-4 py-10 text-center">{buyers.length ? 'No buyers match.' : 'No retail buyers yet. Each retail bill names its buyer.'}</li>{/each}
   </ul>
   {#if foundBuyers.length > limit}<div class="mt-3 flex justify-center"><Button variant="outline" onclick={() => limit += 50}>Show more</Button></div>{/if}
  </Tabs.Content>
 </Tabs.Root>
</div>
