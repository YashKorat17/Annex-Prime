<script lang="ts">
 import { Badge } from '$lib/components/ui/badge';
 import { statusLabels } from '$lib/types';
 let { value }: { value: string } = $props();
</script>
<Badge variant={['low','over','issued'].includes(value)?'default':'outline'}>{statusLabels[value]||value}</Badge>
