<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { ArrowDownLeft, ArrowUpRight } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import { api } from '$lib/api';
 import { pageMemory } from '$lib/router.svelte';
 import { untrack } from 'svelte';
 import { dateLabel, grams, invoiceTypes, kindPath, money, percent, qtyLabel, type ERPRecord, type Kind } from '$lib/types';
 // Where a product goes and where it came from (v2.09): the invoices and retail bills it is on, the newest first, with who has it, and
 // the parties most of it went to. The server reads them from the bills themselves (related.rs product_bills), 30 at a time, only when
 // this opens; settled bills too, which are in no list and so have no page to open.
 let { product, imit }: { product: ERPRecord; imit: boolean } = $props();
 interface Moved { weightMg: number; pieces: number; fineMg: number; amountPaise: number; bills: number }
 interface Row extends Omit<Moved, 'bills'> { id: string; kind: Kind; code: string; date: string; type: string; settled: boolean; party: string; partyId: string; out: boolean; touchBps: number }
 interface Page { data: Row[]; page: number; next: boolean; out?: Moved; in?: Moved; top?: (Moved & { id: string; name: string })[]; cut?: boolean }
 // Come back to from one of its bills, the list stands as it was left, all that was shown of it.
 const memory = pageMemory<{ rev: string | undefined; first: Page | null; rows: Row[]; next: boolean; at: number }>('product-bills'), was = memory.was;
 let first = $state.raw<Page | null>(was?.first ?? null); let rows = $state.raw<Row[]>(was?.rows ?? []); let next = $state(was?.next ?? false); let at = $state(was?.at ?? 1);
 let busy = $state(!was?.first); let error = $state(''); let ask = 0;
 // One row is what a bill moved at one touch.
 const keyOf = (r: Row) => `${r.id}/${r.touchBps}`;
 async function load(page: number) {
  const n = ++ask; busy = true; error = '';
  try {
   const r = await api<Page>(`/related/products/${product.id}/bills?page=${page}`);
   if (n !== ask) return;
   if (page === 1) first = r;
   // A bill saved since the page before moves every row one down, so the last one comes again: it is passed over. A page with
   // nothing new on it is the end.
   const had = new Set(page === 1 ? [] : rows.map(keyOf)), more = r.data.filter(x => !had.has(keyOf(x)));
   rows = page === 1 ? r.data : [...rows, ...more]; next = r.next && more.length > 0; at = page;
  } catch (e) { if (n === ask) error = (e as Error).message; } finally { if (n === ask) busy = false; }
 }
 // Every bill that takes or brings the product changes its stock, and so the product: asked again then, and only then.
 let seen: string | undefined | null = was?.first ? was.rev : null;
 $effect(() => { const rev = product.rev; untrack(() => { if (rev !== seen) { seen = rev; void load(1); } }); });
 $effect(() => memory.keep({ rev: seen ?? undefined, first, rows, next, at }));
 const what = (r: Row) => r.kind === 'retail' ? 'Retail bill' : invoiceTypes[r.type] ?? 'Sales';
 const moved = (m: Pick<Moved, 'weightMg' | 'pieces'>) => qtyLabel(m.weightMg, m.pieces);
 const bills = (n: number) => `${n.toLocaleString('en-IN')} bill${n === 1 ? '' : 's'}`;
 let most = $derived(Math.max(1, ...(first?.top ?? []).map(t => t.weightMg || t.pieces)));
</script>
{#snippet side(label: string, m: Moved | undefined, out: boolean)}<div class="rounded-2xl border p-4">
 <div class="label flex items-center gap-1.5">{#if out}<ArrowUpRight class="size-4 text-emerald-700"/>{:else}<ArrowDownLeft class="size-4 text-blue-700"/>{/if}{label}</div>
 {#if m}<div class="mt-1 text-xl font-semibold tabular-nums">{moved(m)}</div><div class="label tabular-nums">{bills(m.bills)} · {money(m.amountPaise)}{!imit && m.fineMg ? ` · ${grams(m.fineMg)} fine` : ''}</div>
 {:else}<Skeleton class="mt-2 h-6 w-28"/><Skeleton class="mt-2 h-4 w-40"/>{/if}
</div>{/snippet}
{#snippet party(r: Row)}{#if r.partyId}<a class="hover:underline" href={`/customers/${r.partyId}`} translate="no">{r.party || 'A removed customer'}</a>{:else}<span translate="no">{r.party || '—'}</span>{/if}{/snippet}
{#snippet bill(r: Row)}{#if r.settled}<span class="font-medium">{r.code}</span> <span class="label">· settled</span>{:else}<a class="font-medium hover:underline" href={`/${kindPath(r.kind)}/${r.id}`}>{r.code}</a>{/if}{/snippet}

<section class="grid gap-3">
 <h3 class="font-medium">Where it went <span class="label font-normal">· the invoices and retail bills with this product</span></h3>
 {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{:else}
 <div class="grid grid-cols-2 gap-3">{@render side('Went out', first?.out, true)}{@render side('Came in', first?.in, false)}</div>
 {#if first?.cut}<p class="label">The totals add up the latest 2,000 bills.</p>{/if}
 {#if first?.top?.length}<div class="grid gap-2 rounded-2xl border p-4">
  <h4 class="label">Most of it went to</h4>
  <ul class="grid gap-2.5">{#each first.top as t (t.id)}<li class="grid gap-1">
   <div class="flex items-baseline justify-between gap-3 text-sm"><a class="min-w-0 truncate font-medium hover:underline" href={`/customers/${t.id}`} translate="no">{t.name || 'A removed customer'}</a><span class="shrink-0 tabular-nums">{moved(t)} <span class="label">· {bills(t.bills)}</span></span></div>
   <div class="h-1.5 overflow-hidden rounded-full bg-muted"><div class="h-full rounded-full bg-emerald-600" style:width={`${Math.max(2, (t.weightMg || t.pieces) * 100 / most)}%`}></div></div>
  </li>{/each}</ul></div>{/if}
 {#if rows.length}
 <ul class="divide-y rounded-2xl border md:hidden">{#each rows as r (keyOf(r))}<li class="grid grid-cols-[1fr_auto] gap-x-3 px-3 py-2.5 text-sm">
  <span class="min-w-0 truncate">{@render party(r)}</span><span class={['text-right font-semibold tabular-nums', r.out ? 'text-emerald-700' : 'text-blue-700']}>{r.out ? '−' : '+'}{moved(r)}</span>
  <span class="label min-w-0 truncate">{@render bill(r)} · {what(r)} · {dateLabel(r.date)}</span><span class="label text-right tabular-nums">{!imit && r.touchBps ? `${percent(r.touchBps)} · ` : ''}{money(r.amountPaise)}</span></li>{/each}</ul>
 <div class="hidden overflow-x-auto rounded-md border px-2 md:block"><Table.Root class="data-table w-full"><thead><tr><th>Date</th><th>Bill</th><th>Customer</th><th>Type</th>{#if !imit}<th class="num">Touch</th>{/if}<th class="num">Weight</th>{#if !imit}<th class="num">Fine</th>{/if}<th class="num">Amount</th></tr></thead><tbody>
  {#each rows as r (keyOf(r))}<tr><td class="whitespace-nowrap">{dateLabel(r.date)}</td><td class="whitespace-nowrap">{@render bill(r)}</td><td class="max-w-56 truncate">{@render party(r)}</td><td><span class="inline-flex items-center gap-1 whitespace-nowrap">{#if r.out}<ArrowUpRight class="size-3.5 text-emerald-700"/>{:else}<ArrowDownLeft class="size-3.5 text-blue-700"/>{/if}{what(r)}</span></td>{#if !imit}<td class="num">{r.touchBps ? percent(r.touchBps) : '—'}</td>{/if}<td class="num">{r.out ? '−' : '+'}{moved(r)}</td>{#if !imit}<td class="num">{r.fineMg ? grams(r.fineMg) : '—'}</td>{/if}<td class="num">{money(r.amountPaise)}</td></tr>{/each}
 </tbody></Table.Root></div>
 {#if next}<Button variant="outline" size="sm" class="no-print justify-self-start" disabled={busy} onclick={() => load(at + 1)}>{busy ? 'Loading…' : 'Show more'}</Button>{/if}
 {:else if first}<p class="label rounded-md border px-3 py-4">Not on any invoice or retail bill yet.</p>
 {:else}<Skeleton class="h-40 w-full"/>{/if}
 {/if}
</section>
