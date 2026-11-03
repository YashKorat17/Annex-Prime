<script lang="ts">
 import { LifeBuoy } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 // A link that will not open: unknown, paused or past its end time. The API's message says which.
 let {message}:{message:string}=$props();
</script>

<svelte:head><title>Page unavailable · AnnexPrime</title></svelte:head>
<div class="grid min-h-dvh place-items-center p-6">
 <div class="grid max-w-sm justify-items-center gap-3 text-center">
  <img src="/brand.svg" alt="" class="size-9"/>
  <h1 class="text-lg font-semibold">This page cannot open</h1>
  <p class="text-muted-foreground" role="alert">{message}</p>
  <Button variant="outline" href="/help"><LifeBuoy data-icon="inline-start"/>Customer care</Button>
 </div>
</div>
