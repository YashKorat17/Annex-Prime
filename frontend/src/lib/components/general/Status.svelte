<script lang="ts">
 import { Badge } from '$lib/components/ui/badge';
 import { statusLabels } from '$lib/types';
 let { value }: { value: string } = $props();
</script>
<Badge variant={['low','issued'].includes(value)?'default':'outline'} class={value==='over'?'border-red-500/50 bg-red-500/15 text-red-800':value==='near'?'border-amber-500/50 bg-amber-500/15 text-amber-800':''}>{statusLabels[value]||value}</Badge>
