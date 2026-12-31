<script lang="ts">
 import { ArrowLeft, Scale } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import * as Empty from '$lib/components/ui/empty';
 import * as Table from '$lib/components/ui/table';
 import { fit } from '$lib/fit';
 import { enough, meltLosses, type WeighedMelt } from '$lib/meltcheck';
 import { dateLabel, grams, percent, signedGrams } from '$lib/types';
 import SeriesChart from '../general/SeriesChart.svelte';
 // What the company's meltings lose, in percent of what went in: over time, by how much was melted, and melting by melting. It is made
 // of the batches weighed before and after, the newest first, which the page has already for its check of each difference.
 let { weighed, metal, back, open }: { weighed: WeighedMelt[]; metal: string; back: () => void; open: (id: string) => void } = $props();

 let rows = $derived(weighed.filter(x => x.inputMg > 0));
 let sums = $derived(meltLosses(rows));
 // A share as people say it: a loss is 0.40%, and what came out heavier than it went in is +0.40%.
 const said = (share: number) => { const bps = Math.round(Math.abs(share) * 10000); return `${share > 0 && bps ? '+' : ''}${percent(bps)}`; };
 // The chart reads from left to right, so the oldest of the newest forty comes first. A loss stands up from the line, a gain hangs.
 let drawn = $derived(rows.slice(0, 40).reverse());
 let xs = $derived(drawn.map((_, i) => String(i)));
 let losses = $derived(drawn.map(x => -x.diffMg * 100 / x.inputMg));
 let usual = $derived(drawn.map(() => -(sums?.usual ?? 0) * 100));
 const asPercent = (v: number) => `${v < 0 ? '+' : ''}${percent(Math.round(Math.abs(v) * 100))}`;
 let limit = $state(15);
 const tiles = 'rounded-xl border bg-white p-3.5';
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-center gap-2">
  <Button variant="ghost" size="sm" onclick={back}><ArrowLeft data-icon="inline-start"/>Batches</Button>
  <h2 class="min-w-0 flex-1 truncate text-lg font-semibold">Melting loss analysis</h2>
 </div>

 {#if !sums}
  <Empty.Root class="rounded-xl border bg-white">
   <Empty.Header><Empty.Media variant="icon"><Scale/></Empty.Media><Empty.Title>Nothing to analyse yet</Empty.Title><Empty.Description>Enter the weight after melting on a batch, and what it lost shows here.</Empty.Description></Empty.Header>
  </Empty.Root>
 {:else}
  <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
   <div class={tiles}>
    <div class="label text-xs">Usual loss</div>
    <div class="mt-1 text-2xl font-semibold tabular-nums" {@attach fit}>{said(sums.usual)}</div>
    <div class="label text-xs">The middle one of {sums.count}</div>
   </div>
   <div class={tiles}>
    <div class="label text-xs">Loss of all the metal melted</div>
    <div class="mt-1 text-2xl font-semibold tabular-nums" {@attach fit}>{said(sums.average)}</div>
    <div class="label text-xs">{signedGrams(rows.reduce((t, x) => t + x.diffMg, 0))}</div>
   </div>
   <div class={tiles}>
    <div class="label text-xs">Most lose between</div>
    <div class="mt-1 text-2xl font-semibold tabular-nums" {@attach fit}>{said(sums.least)} – {said(sums.most)}</div>
    <div class="label text-xs">4 of 5 meltings</div>
   </div>
   <div class={tiles}>
    <div class="label text-xs">The prediction was off by</div>
    <div class="mt-1 text-2xl font-semibold tabular-nums" {@attach fit}>{sums.off === null ? '—' : percent(Math.round(sums.off * 10000))}</div>
    <div class="label text-xs">{sums.off === null ? `Needs more than ${enough} meltings` : `On average, over ${sums.tried}`}</div>
   </div>
  </div>

  <section class="grid gap-3 rounded-xl border bg-white p-4" aria-label="Loss of each melting">
   <div><h3 class="font-semibold">Loss of each melting</h3><p class="label text-xs">In percent of the weight that went in, the newest on the right.</p></div>
   <SeriesChart label={`Loss of each ${metal} melting in percent`} {xs} series={[{ name: 'Loss', values: losses, slot: 1, bars: true }, { name: 'Usual', values: usual, slot: 2, dashed: true }]} format={asPercent} dateOf={x => dateLabel(drawn[Number(x)]?.date ?? '')}/>
  </section>

  <section class="grid gap-3 rounded-xl border bg-white p-4" aria-label="Loss by weight">
   <div><h3 class="font-semibold">Loss by weight</h3><p class="label text-xs">A small melt often loses a larger share than a big one.</p></div>
   <div class="overflow-x-auto rounded-lg border">
    <Table.Root>
     <Table.Header><Table.Row><Table.Head>Input weight</Table.Head><Table.Head class="text-right">Meltings</Table.Head><Table.Head class="text-right">Usual loss</Table.Head><Table.Head class="text-right">Average loss</Table.Head></Table.Row></Table.Header>
     <Table.Body>
      {#each sums.bands as b (b.fromMg)}
       <Table.Row><Table.Cell class="whitespace-nowrap tabular-nums">{#if !b.fromMg}Under {grams(b.toMg)}{:else if b.toMg === Infinity}{grams(b.fromMg)} or more{:else}{grams(b.fromMg)} – {grams(b.toMg)}{/if}</Table.Cell><Table.Cell class="text-right tabular-nums">{b.count}</Table.Cell><Table.Cell class="text-right font-medium tabular-nums">{said(b.usual)}</Table.Cell><Table.Cell class="text-right tabular-nums">{said(b.average)}</Table.Cell></Table.Row>
      {/each}
     </Table.Body>
    </Table.Root>
   </div>
  </section>

  <section class="grid gap-3 rounded-xl border bg-white p-4" aria-label="Meltings">
   <h3 class="font-semibold">Meltings</h3>
   <div class="divide-y rounded-lg border">
    {#each rows.slice(0, limit) as x (x.id)}
     <button type="button" class="hover:bg-muted/50 grid w-full grid-cols-[minmax(0,1fr)_auto] items-center gap-3 px-3 py-2.5 text-left" onclick={() => open(x.id)}>
      <span class="min-w-0"><span class="block truncate text-sm font-medium" translate="no">{x.name || x.code}</span><span class="label block text-xs">{dateLabel(x.date)} · {grams(x.inputMg)}</span></span>
      <span class="text-right tabular-nums"><span class={['block text-sm font-semibold', x.diffMg < 0 ? 'text-red-700' : x.diffMg > 0 ? 'text-emerald-700' : '']}>{said(x.diffMg / x.inputMg)}</span><span class="label block text-xs">{signedGrams(x.diffMg)}</span></span>
     </button>
    {/each}
   </div>
   {#if rows.length > limit}<Button variant="outline" size="sm" class="justify-self-center" onclick={() => limit += 15}>Show more</Button>{/if}
  </section>
 {/if}
</div>
