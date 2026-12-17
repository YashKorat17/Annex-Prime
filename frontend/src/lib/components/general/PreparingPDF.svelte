<script lang="ts">
 import { fade } from 'svelte/transition';
 import { Spinner } from '$lib/components/ui/spinner';
 import { pdf } from '$lib/waiting.svelte';
 // The panel over the page while a PDF is made (waiting.svelte.ts): dark frosted glass with the spinner, as iOS shows it.
</script>
{#if pdf.making}
 <div class="no-print pointer-events-none fixed inset-0 z-[100] grid place-items-center" role="status" aria-live="polite" out:fade={{duration:180}}>
  <div class="grid justify-items-center gap-3 rounded-2xl bg-neutral-900/75 px-7 py-6 text-white shadow-2xl backdrop-blur-xl dark:bg-neutral-800/75"><Spinner class="size-9" aria-label="Preparing PDF"/><span class="text-sm font-medium">Preparing PDF…</span></div>
 </div>
{/if}
