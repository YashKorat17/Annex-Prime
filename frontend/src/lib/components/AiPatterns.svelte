<script lang="ts">
 // AI → Patterns: the repeating patterns found in the sales and profit (the server's internal/patterns), each learnt from
 // older days and checked on newer days it never saw. Only an active one goes into the forecast and the product demand;
 // the rest show why not (no clear effect, made predictions worse, too little history). Every day's check is kept in the
 // statistics database, so the history shows how often a pattern passed and failed.
 import { Repeat } from '@lucide/svelte';
 import { Badge } from '$lib/components/ui/badge';
 import * as Table from '$lib/components/ui/table';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { dateLabel, grams, money } from '$lib/types';
 import type { FoundPattern, Insights, PatternStatus } from '$lib/ai';

 let { ai }: { ai: Insights } = $props();

 const series = $derived<[string, string][]>(ai.imitation
  ? [['sales:amount', 'Sales · amount'], ['sales:weight', 'Sales · weight'], ['profit:amount', 'Profit · amount']]
  : [['sales:amount', 'Sales · amount'], ['sales:weight', 'Sales · weight'], ['sales:fine', 'Sales · fine'], ['profit:amount', 'Profit · amount'], ['profit:fine', 'Profit · fine']]);
 let pick = $state('sales:amount');
 const current = $derived(series.some(([k]) => k === pick) ? pick : 'sales:amount');
 const list = $derived<FoundPattern[]>(ai.patternBook?.[current] ?? []);
 const inGrams = $derived(current.endsWith(':weight') || current.endsWith(':fine'));
 const value = (v: number) => (inGrams ? grams(Math.round(v)) : money(Math.round(v)));

 const statusWords: Record<PatternStatus, string> = { active: 'Used', weak: 'No clear effect', error: 'Error', learning: 'Learning' };
 const statusVariant = (s: PatternStatus) => (s === 'active' ? 'default' : s === 'error' ? 'destructive' : s === 'weak' ? 'outline' : 'secondary') as 'default' | 'destructive' | 'outline' | 'secondary';
 const pctOf = (f: number) => `${f >= 1 ? '+' : ''}${Math.round((f - 1) * 100)}%`;
 const usesWords = (p: FoundPattern) => (p.uses.length ? p.uses.map((u) => (u === 'forecast' ? 'Forecast' : u === 'demand' ? 'Demand' : u)).join(' · ') : 'Shown only: the models follow it');
 const counts = $derived({ used: list.filter((p) => p.status === 'active').length, error: list.filter((p) => p.status === 'error').length, learning: list.filter((p) => p.status === 'learning').length });
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-center justify-between gap-3">
  <div class="flex items-start gap-2.5"><Repeat class="mt-0.5 size-4 shrink-0" /><div><h2 class="font-semibold">Patterns, checked before they are used</h2><p class="label">Learnt from older days, tried on newer days they never saw. {counts.used} used · {counts.error} with errors · {counts.learning} learning.</p></div></div>
  <ToggleGroup.Root type="single" variant="outline" size="sm" value={current} onValueChange={(v) => { if (v) pick = v; }} aria-label="Series" class="flex-wrap">
   {#each series as [k, label] (k)}<ToggleGroup.Item value={k}>{label}</ToggleGroup.Item>{/each}
  </ToggleGroup.Root>
 </div>

 {#if !list.length}
  <p class="label rounded-lg border px-4 py-10 text-center">No patterns yet: they are looked for once this series has sales.</p>
 {:else}
  <div class="grid gap-4 lg:grid-cols-2">
   {#each list as p (p.id)}
    <section class="min-w-0 rounded-lg border">
     <div class="flex flex-wrap items-start justify-between gap-2 border-b px-4 py-3">
      <div class="min-w-0">
       <h3 class="font-medium">{p.title}</h3>
       <p class="label">{p.detail || (p.kind === 'festival' ? 'A festival day of the calendar.' : '')}</p>
      </div>
      <div class="flex shrink-0 flex-wrap items-center gap-1.5">
       {#if p.next}<Badge variant="outline">Next {dateLabel(p.next)}</Badge>{/if}
       <Badge variant={statusVariant(p.status)}>{statusWords[p.status]}</Badge>
      </div>
     </div>
     {#if p.problem}<p class={['border-b px-4 py-2 text-sm', p.status === 'error' ? 'text-destructive' : 'text-muted-foreground']}>{p.problem}</p>{/if}
     {#if p.factors?.length}
      <div class="no-scrollbar flex gap-1.5 overflow-x-auto border-b px-4 py-2.5">
       {#each p.factors as f, i (i)}<span class={['shrink-0 rounded-md border px-2 py-1 text-xs tabular-nums', f >= 1.1 ? 'border-emerald-300 bg-emerald-50 text-emerald-900' : f <= 0.9 ? 'bg-muted' : '']} title={`${p.labels[i]}: ${f.toFixed(2)}× an ordinary day`}>{p.labels[i]} <b>{pctOf(f)}</b></span>{/each}
      </div>
     {/if}
     <Table.Root class="text-sm">
      <Table.Body>
       <Table.Row><Table.Cell class="label pl-4">Goes into</Table.Cell><Table.Cell class="pr-4 text-right">{p.status === 'active' ? usesWords(p) : 'Nothing until it passes'}</Table.Cell></Table.Row>
       {#if p.check}
        <Table.Row><Table.Cell class="label pl-4">Checked on</Table.Cell><Table.Cell class="pr-4 text-right">{dateLabel(p.check.from)} – {dateLabel(p.check.to)} · {p.check.days} day{p.check.days === 1 ? '' : 's'}</Table.Cell></Table.Row>
        <Table.Row><Table.Cell class="label pl-4">Error a day without · with it</Table.Cell><Table.Cell class="pr-4 text-right tabular-nums">{value(p.check.baseError)} · {value(p.check.withError)}</Table.Cell></Table.Row>
        <Table.Row><Table.Cell class="label pl-4">Error it removed</Table.Cell><Table.Cell class={['pr-4 text-right font-medium tabular-nums', p.check.gain < 0 && 'text-destructive']}>{p.check.gain >= 0 ? '' : '−'}{Math.abs(Math.round(p.check.gain * 100))}%</Table.Cell></Table.Row>
       {/if}
       <Table.Row><Table.Cell class="label pl-4">History behind it</Table.Cell><Table.Cell class="pr-4 text-right">{p.kind === 'festival' ? `Seen ${p.support} time${p.support === 1 ? '' : 's'}` : `${p.support} days`}{p.capped ? ` · ${p.capped} unusual day${p.capped === 1 ? '' : 's'} held to a cap` : ''}</Table.Cell></Table.Row>
       <Table.Row><Table.Cell class="label pl-4">Checks, last 90 days</Table.Cell><Table.Cell class="pr-4 text-right">{p.history.checks ? `${p.history.used} passed · ${p.history.errors} error${p.history.errors === 1 ? '' : 's'} · ${p.history.weak} unclear` : 'First check today'}{p.history.since ? ` · kept since ${dateLabel(p.history.since)}` : ''}</Table.Cell></Table.Row>
      </Table.Body>
     </Table.Root>
     {#if p.history.recent.length > 1}
      <div class="flex items-end gap-0.5 border-t px-4 py-2.5" aria-label="Recent checks">
       {#each p.history.recent as r (r.day)}<span class={['h-5 flex-1 rounded-sm', r.status === 'active' ? 'bg-emerald-500' : r.status === 'error' ? 'bg-destructive' : r.status === 'weak' ? 'bg-muted-foreground/40' : 'bg-muted']} title={`${dateLabel(r.day)}: ${statusWords[r.status]}, ${Math.round(r.gain * 100)}% of the error removed`}></span>{/each}
      </div>
     {/if}
    </section>
   {/each}
  </div>
 {/if}
</div>
