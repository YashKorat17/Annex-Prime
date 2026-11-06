<script lang="ts">
 import { ChevronRight } from '@lucide/svelte';
 import { apps } from '$lib/menu';
 import type { User } from '$lib/types';
 // /apps (More apps in the sidebar): the pages the sidebar leaves out, as big buttons in their sections. Each person sees the ones their role
 // opens, as the sidebar shows them.
 let { user }: { user: User } = $props();
 let sections = $derived(apps(user));
</script>
<div class="grid gap-6">
 <div><h2 class="text-xl font-semibold">More apps</h2><p class="label">Everything else in AnnexPrime. Ctrl K finds any of them by name too.</p></div>
 {#each sections as s (s.title)}
  <section class="grid gap-2" aria-label={s.title}>
   <h3 class="label font-medium tracking-wide uppercase">{s.title}</h3>
   <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
    {#each s.items as item (item.href)}
     <a href={item.href} class="group flex items-center gap-3 rounded-lg border bg-white p-4 transition-colors hover:border-black hover:bg-muted/40">
      <span class="grid size-11 shrink-0 place-items-center rounded-lg bg-black text-white"><item.icon class="size-5"/></span>
      <span class="min-w-0 flex-1"><span class="block font-semibold">{item.label}</span>{#if item.about}<span class="label block truncate">{item.about}</span>{/if}</span>
      <ChevronRight class="text-muted-foreground size-4 shrink-0 transition-transform group-hover:translate-x-0.5"/>
     </a>
    {/each}
   </div>
  </section>
 {/each}
</div>
