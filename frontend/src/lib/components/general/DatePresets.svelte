<script lang="ts">
 import { Button } from '$lib/components/ui/button';
 import { today } from '$lib/types';
 // Small buttons under a statement's From and To (v1.84): each sets both dates at once, the one in use is black. The
 // financial year is India's, April to March. allTo: what To becomes for All, where a blank From already means everything.
 let { from = $bindable(''), to = $bindable(''), allTo = today(), onpick }: { from?: string; to?: string; allTo?: string; onpick?: () => void } = $props();
 // Days are counted in UTC from the calendar parts of today, so no clock change or time zone moves a month's end.
 const iso = (y: number, m: number, d: number) => new Date(Date.UTC(y, m - 1, d)).toISOString().slice(0, 10);
 let ranges = $derived.by(() => {
  const t = today(), [y, m, d] = t.split('-').map(Number), fy = m >= 4 ? y : y - 1;
  return [
   { name: 'Today', from: t, to: t },
   { name: 'Last 7 days', from: iso(y, m, d - 6), to: t },
   { name: 'This month', from: iso(y, m, 1), to: t },
   { name: 'Last month', from: iso(y, m - 1, 1), to: iso(y, m, 0) },
   { name: 'Last 3 months', from: iso(y, m - 2, 1), to: t },
   { name: 'This financial year', from: iso(fy, 4, 1), to: t },
   { name: 'Last financial year', from: iso(fy - 1, 4, 1), to: iso(fy, 3, 31) },
   { name: 'All', from: '', to: allTo },
  ];
 });
 // On the first of a month two ranges can be the same days: only the first of them shows as chosen.
 let on = $derived(ranges.findIndex(r => r.from === from && r.to === to));
</script>
<div class="no-print flex flex-wrap gap-1.5" role="group" aria-label="Quick dates">
 {#each ranges as r, i (r.name)}<Button type="button" size="xs" class="rounded-full px-2.5" variant={i === on ? 'default' : 'outline'} aria-pressed={i === on} onclick={() => { from = r.from; to = r.to; onpick?.(); }}>{r.name}</Button>{/each}
</div>
