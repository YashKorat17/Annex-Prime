<script lang="ts">
 import { untrack } from 'svelte';
 import { Merge } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Table from '$lib/components/ui/table';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { inOrder, togetherOf } from '$lib/mergeworks';
 import { dateLabel, grams, money, workPieces, type ERPRecord } from '$lib/types';
 // The works ticked on the works board, made one (v2.20): what each brings, what they come to together, and the day the merged work
 // counts on, which is asked only when theirs differ. merge saves it and answers with what the server said.
 let { open = $bindable(false), works, merge, done }: { open?: boolean; works: ERPRecord[]; merge: (ids: string[], date: string) => Promise<{ message: string }>; done: () => void } = $props();
 let busy = $state(false); let error = $state(''); let date = $state('');
 // The rows stay as they were while the window closes, when the works are gone from the list already.
 let rows = $state.raw<ERPRecord[]>([]);
 $effect(() => { if (open) untrack(() => { rows = inOrder(works); date = rows[0]?.date ?? ''; error = ''; }); });
 let sum = $derived(togetherOf(rows)); let first = $derived(rows[0]?.date ?? ''); let last = $derived(rows.at(-1)?.date ?? '');
 // A column nobody has a figure in stays out.
 let shows = $derived({ given: rows.some(r => r.weightMg), back: rows.some(r => r.returnMg), net: rows.some(r => r.netMg), pieces: rows.some(r => workPieces(r)) });
 async function save(e: SubmitEvent) {
  e.preventDefault(); if (busy) return;
  busy = true; error = '';
  try { const r = await merge(rows.map(x => x.id), date); toast.success(r.message); open = false; done(); }
  catch (x) { error = (x as Error).message; } finally { busy = false; }
 }
</script>
<Dialog.Root bind:open><Dialog.Content class="max-h-[92dvh] overflow-y-auto sm:max-w-2xl">
 <Dialog.Header><Dialog.Title>Merge {rows.length} works into one?</Dialog.Title><Dialog.Description><span translate="no">{rows[0]?.code}</span> stays and holds them all; the others leave the lists. <span translate="no">{rows[0]?.customerName}</span>’s balance and your stock stay as they are.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={save}>
  <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Work</th>{#if shows.given}<th class="num">Given</th>{/if}{#if shows.back}<th class="num">Returned</th>{/if}{#if shows.net}<th class="num">Net weight</th>{/if}{#if shows.pieces}<th class="num">Pieces</th>{/if}<th class="num">Amount</th></tr></thead><tbody>
   {#each rows as r (r.id)}<tr><td><span class="font-medium" translate="no">{r.code}</span><div class="label whitespace-nowrap">{dateLabel(r.date)}</div></td>{#if shows.given}<td class="num">{r.weightMg ? grams(r.weightMg) : '—'}</td>{/if}{#if shows.back}<td class="num">{r.returnMg ? grams(r.returnMg) : '—'}</td>{/if}{#if shows.net}<td class="num">{r.netMg ? grams(r.netMg) : '—'}</td>{/if}{#if shows.pieces}<td class="num">{workPieces(r) || '—'}</td>{/if}<td class="num">{money(r.amountPaise)}</td></tr>{/each}
   <tr class="bg-muted font-semibold"><td>Together</td>{#if shows.given}<td class="num">{grams(sum.weightMg)}</td>{/if}{#if shows.back}<td class="num">{grams(sum.returnMg)}</td>{/if}{#if shows.net}<td class="num">{grams(sum.netMg)}</td>{/if}{#if shows.pieces}<td class="num">{sum.pieces.toLocaleString('en-IN')}</td>{/if}<td class="num">{money(sum.amountPaise)}</td></tr>
  </tbody></Table.Root></div>
  {#if first !== last}<label class="grid gap-1.5 sm:max-w-xs"><span class="label">Date of the merged work</span><Input type="date" required min={first} max={last} bind:value={date}/>{#if first.slice(0, 7) !== last.slice(0, 7)}<span class="label text-amber-800">These are of different months: statements and pay slips count the whole amount on this date.</span>{/if}</label>{/if}
  {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
  <div class="flex justify-end gap-2"><Button type="button" variant="ghost" onclick={() => open = false}>Keep them apart</Button><Button type="submit" disabled={busy || rows.length < 2}><Merge data-icon="inline-start"/>{busy ? 'Merging…' : 'Merge'}</Button></div>
 </form>
</Dialog.Content></Dialog.Root>
