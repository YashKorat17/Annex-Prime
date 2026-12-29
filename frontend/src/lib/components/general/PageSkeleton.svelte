<script lang="ts">
 // The shape of a page before its records are here, in about the room they will take, so nothing jumps when they come.
 import { Skeleton } from '$lib/components/ui/skeleton';
 let { shape = 'list', rows = 8 }: { shape?: 'list' | 'detail' | 'form'; rows?: number } = $props();
</script>
<div role="status" aria-label="Loading…" class="grid gap-4">
 {#if shape==='list'}
  <!-- As the lists draw: cards on a phone, a table from a tablet on. -->
  <div class="grid gap-2 md:hidden">{#each {length:Math.min(rows,6)} as _,i (i)}<Skeleton class="h-24 rounded-2xl"/>{/each}</div>
  <div class="hidden rounded-2xl border px-2 md:block"><div class="flex h-10 items-center gap-6 border-b px-2">{#each {length:5} as _,i (i)}<Skeleton class="h-3 flex-1"/>{/each}</div>
   {#each {length:rows} as _,i (i)}<div class="flex h-14 items-center gap-6 border-b px-2 last:border-b-0"><Skeleton class="h-4 flex-[1.6]"/>{#each {length:4} as _,j (j)}<Skeleton class="h-4 flex-1"/>{/each}</div>{/each}</div>
 {:else if shape==='detail'}
  <div class="grid w-full max-w-5xl gap-5 justify-self-center rounded-2xl border bg-white p-4 md:p-6"><div class="flex items-start justify-between gap-4"><div class="grid gap-2"><Skeleton class="h-7 w-52"/><Skeleton class="h-4 w-36"/></div><Skeleton class="h-9 w-28"/></div>
   <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">{#each {length:4} as _,i (i)}<Skeleton class="h-20 rounded-2xl"/>{/each}</div>
   <Skeleton class="h-64 rounded-2xl"/></div>
 {:else}
  <div class="grid gap-4 rounded-2xl border bg-white p-4 sm:grid-cols-2 md:p-6">{#each {length:6} as _,i (i)}<div class="grid gap-1.5"><Skeleton class="h-3.5 w-24"/><Skeleton class="h-9"/></div>{/each}<Skeleton class="h-40 rounded-2xl sm:col-span-2"/></div>
 {/if}
</div>
