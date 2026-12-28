<script lang="ts">
 import { grams, limitNames, limitRoom, money, type LimitUse } from '$lib/types';
 // A party's limits, each with how full it is and the room left: green with room, amber from four fifths on, red once it is passed. On
 // the party's own page at their balance now; on a bill or payment at what it would leave.
 let { uses, wide = false }: { uses: LimitUse[]; wide?: boolean } = $props();
</script>
<div class={['grid gap-4', wide && 'sm:grid-cols-2']}>
 {#each uses as u (u.of)}{const f = $derived(u.of.endsWith('fine') ? grams : money)}{const over = $derived(u.left < 0)}{const near = $derived(!over && u.pct >= 80)}
  <div class="grid gap-1.5 tabular-nums">
   <div class="flex flex-wrap items-baseline justify-between gap-x-2 text-sm"><span class="font-medium">{limitNames[u.of]}</span><span class="text-muted-foreground">{f(u.used)} of {f(u.limit)}</span></div>
   <div class="bg-foreground/10 h-2 overflow-hidden rounded-full" role="meter" aria-label={limitNames[u.of]} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.min(100, Math.round(u.pct))}><div class={['h-full rounded-full transition-[width,background-color] duration-300', over ? 'bg-red-600' : near ? 'bg-amber-500' : 'bg-emerald-600']} style:width={`${Math.min(100, u.pct)}%`}></div></div>
   <div class="flex items-baseline justify-between gap-2 text-xs"><span class={over ? 'font-semibold text-red-700' : near ? 'font-semibold text-amber-800' : 'text-muted-foreground'}>{limitRoom(u)}</span><span class="text-muted-foreground">{Math.min(999, Math.round(u.pct))}% used</span></div>
  </div>
 {/each}
</div>
