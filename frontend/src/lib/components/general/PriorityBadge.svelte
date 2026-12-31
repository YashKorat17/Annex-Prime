<script lang="ts">
 import { grams, priorityLabels, priorityOf, shortShare, type Priority } from '$lib/types';
 // A low stock row's urgency: High (red), Medium (amber) or Low. priority: one worked out elsewhere (the Low stock tab's, from
 // AnnexOne AI's demand); none: by the gap, High when half or more of the minimum is missing, Medium from a fifth. note: its hover text.
 let { held, min, priority, note }: { held: number; min: number; priority?: Priority; note?: string } = $props();
 let p=$derived(priority??priorityOf(held,min));
</script>
<span class={['inline-flex items-center rounded-full px-2 py-0.5 text-xs font-semibold whitespace-nowrap',p==='high'?'bg-red-600 text-white':p==='medium'?'bg-amber-500 text-[#1d1d1f]':'border bg-muted text-foreground']} title={note??`Short ${grams(Math.max(0,min-held))}: ${Math.round(shortShare(held,min)*100)}% of the minimum is missing`}>{priorityLabels[p]} priority</span>
