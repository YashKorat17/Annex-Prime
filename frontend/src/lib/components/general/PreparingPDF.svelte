<script lang="ts">
 import { fade } from 'svelte/transition';
 import { Spinner } from '$lib/components/ui/spinner';
 import { making } from '$lib/waiting.svelte';
 // The panel over the page while a PDF or another download is made (waiting.svelte.ts): dark frosted glass with the spinner, as iOS shows it.
</script>
{#if making.now.length}
 {const words=$derived(making.now.at(-1)==='PDF'?'Preparing PDF…':'Preparing download…')}
 <div class="no-print pointer-events-none fixed inset-0 z-[100] grid place-items-center" role="status" aria-live="polite" out:fade={{duration:180}}>
  <div class="grid justify-items-center gap-3 rounded-2xl bg-neutral-900/75 px-7 py-6 text-white shadow-2xl backdrop-blur-xl dark:bg-neutral-800/75"><Spinner class="size-9" aria-label={words}/><span class="text-sm font-medium">{words}</span></div>
 </div>
{/if}
