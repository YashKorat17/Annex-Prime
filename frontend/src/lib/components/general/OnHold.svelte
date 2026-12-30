<script module lang="ts">
 import { dateLabel, qtyLabel } from '$lib/types';
 import { holdQty, holdText, type Hold } from '$lib/onhold';
 export { holdDocs };
</script>
<script lang="ts">
 import { Hourglass } from '@lucide/svelte';
 import * as Popover from '$lib/components/ui/popover';
 // The Pending tag of a product that is on invoices or works still pending (onhold.ts): how much of its stock they hold, and on a click
 // which documents they are, each a link. stock: what the product holds, so the window can say what is left after them.
 let { hold, stock }: { hold?: Hold; stock?: { mg: number; pcs: number } } = $props();
</script>
<!-- The documents themselves, the one that has waited longest first; the product's page lists them without a click. -->
{#snippet holdDocs(hold: Hold, stock?: { mg: number; pcs: number })}
 <ul class="divide-y">{#each hold.docs as d, i (`${d.kind}${d.id}${d.touchBps}${i}`)}<li class="flex items-start justify-between gap-3 px-3 py-2 text-sm">
  <div class="min-w-0">{#if d.id}<a class="font-medium hover:underline" href={`/${d.kind}/${d.id}`} translate="no">{d.code}</a>{:else}<span class="font-medium">{d.kind === 'works' ? 'A pending work' : 'A pending invoice'}</span>{/if}<div class="label truncate"><span translate="no">{d.party}</span>{d.party ? ' · ' : ''}{dateLabel(d.date)}</div></div>
  <div class="shrink-0 text-right tabular-nums">{holdQty(d)}{#if !d.counts}<div class="label">Stock not taken</div>{/if}</div>
 </li>{/each}</ul>
 {#if stock && (hold.outMg || hold.outPcs)}<p class="border-t px-3 py-2 text-sm tabular-nums"><span class="label">In stock</span> {qtyLabel(stock.mg, stock.pcs)} <span class="label">· left after these</span> <span class={['font-semibold', (stock.mg < hold.outMg || stock.pcs < hold.outPcs) && 'text-destructive']}>{qtyLabel(stock.mg - hold.outMg, stock.pcs - hold.outPcs)}</span></p>{/if}
{/snippet}
{#if hold?.docs.length}
<Popover.Root>
 <Popover.Trigger class="relative z-10 inline-flex w-fit cursor-pointer items-center gap-1 rounded-full bg-amber-500/15 px-2 py-0.5 text-left text-[11px] font-medium text-amber-800 tabular-nums hover:bg-amber-500/25" title="On pending invoices or works: see which"><Hourglass class="size-3 shrink-0"/>{holdText(hold)}</Popover.Trigger>
 <Popover.Content align="start" class="w-80 max-w-[calc(100vw-2rem)] gap-0 p-0"><p class="border-b px-3 py-2 text-sm font-medium">On pending invoices and works</p><div class="max-h-72 overflow-y-auto">{@render holdDocs(hold, stock)}</div></Popover.Content>
</Popover.Root>
{/if}
