<script lang="ts">
 import { Badge } from '$lib/components/ui/badge';
 import { statusLabels } from '$lib/types';
 let { value }: { value: string } = $props();
 // A soft capsule whose colour says how things stand: green is settled or in order, amber is under way or close to a limit, red wants
 // looking into, blue is new; what is over with and what only names a thing stay grey.
 const tones: Record<string, string> = {
  paid: 'g', completed: 'g', ok: 'g', accepted: 'g', ready: 'g', resolved: 'g', in: 'g', converted: 'g',
  partial: 'a', draft: 'a', near: 'a', in_progress: 'a', running: 'a', working: 'a', paused: 'a', check: 'a',
  issued: 'r', unpaid: 'r', over: 'r', low: 'r', failed: 'r', rejected: 'r', new: 'b', open: 'b',
 };
 const looks: Record<string, string> = { g: 'bg-emerald-500/15 text-emerald-700', a: 'bg-amber-500/15 text-amber-800', r: 'bg-red-500/12 text-red-700', b: 'bg-blue-500/12 text-blue-700' };
</script>
<Badge variant="secondary" class={looks[tones[value]]??''}>{statusLabels[value]||value}</Badge>
