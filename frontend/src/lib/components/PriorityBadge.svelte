<script lang="ts">
 import { grams, priorityLabels, priorityOf, shortShare } from '$lib/types';
 // A low stock row's urgency: High (red) when half or more of the minimum is missing, Medium (amber) from a fifth, else Low.
 let { held, min }: { held: number; min: number } = $props();
 let p=$derived(priorityOf(held,min));
</script>
<span class={['inline-flex items-center rounded-full px-2 py-0.5 text-xs font-semibold whitespace-nowrap',p==='high'?'bg-red-600 text-white':p==='medium'?'bg-amber-500 text-black':'border bg-muted text-foreground']} title={`Short ${grams(Math.max(0,min-held))}: ${Math.round(shortShare(held,min)*100)}% of the minimum is missing`}>{priorityLabels[p]} priority</span>
