<script lang="ts">
 import { ArrowUpRight } from '@lucide/svelte';
 import { apps } from '$lib/menu';
 import type { User } from '$lib/types';
 // /apps (More apps in the sidebar): the pages the sidebar leaves out, styled as quick-launch app cards grouped by section.
 let { user }: { user: User } = $props();
 let sections = $derived(apps(user));
 const sectionTones: Record<string, string> = {
  Insights: 'bg-violet-500/12 text-violet-600 ring-violet-500/20 dark:bg-violet-400/15 dark:text-violet-300 dark:ring-violet-400/25',
  Sales: 'bg-blue-500/12 text-blue-600 ring-blue-500/20 dark:bg-blue-400/15 dark:text-blue-300 dark:ring-blue-400/25',
  Inventory: 'bg-amber-500/12 text-amber-700 ring-amber-500/20 dark:bg-amber-400/15 dark:text-amber-300 dark:ring-amber-400/25',
  Finance: 'bg-emerald-500/12 text-emerald-700 ring-emerald-500/20 dark:bg-emerald-400/15 dark:text-emerald-300 dark:ring-emerald-400/25',
  Planning: 'bg-indigo-500/12 text-indigo-600 ring-indigo-500/20 dark:bg-indigo-400/15 dark:text-indigo-300 dark:ring-indigo-400/25',
  Work: 'bg-orange-500/12 text-orange-700 ring-orange-500/20 dark:bg-orange-400/15 dark:text-orange-300 dark:ring-orange-400/25',
  Online: 'bg-cyan-500/12 text-cyan-700 ring-cyan-500/20 dark:bg-cyan-400/15 dark:text-cyan-300 dark:ring-cyan-400/25',
  Files: 'bg-sky-500/12 text-sky-700 ring-sky-500/20 dark:bg-sky-400/15 dark:text-sky-300 dark:ring-sky-400/25',
  Workspace: 'bg-primary/10 text-primary ring-primary/15',
  AnnexOne: 'bg-rose-500/12 text-rose-700 ring-rose-500/20 dark:bg-rose-400/15 dark:text-rose-300 dark:ring-rose-400/25',
 };
 const toneFor = (title: string) => sectionTones[title] ?? 'bg-muted text-foreground ring-border';
</script>
<div class="grid gap-7">
 <div>
  <h2 class="text-xl font-semibold tracking-tight">More apps</h2>
  <p class="label mt-0.5">Everything else in AnnexOne. Press Ctrl K to jump to any page by name.</p>
 </div>
 {#each sections as s (s.title)}
  {@const iconTone = toneFor(s.title)}
  <section class="grid gap-3" aria-label={s.title}>
   <div class="flex items-center gap-2">
    <h3 class="text-xs font-semibold tracking-wider text-muted-foreground uppercase">{s.title}</h3>
    <span class="h-px flex-1 bg-border/60"></span>
   </div>
   <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
    {#each s.items as item (item.href)}
     <a href={item.href} class="group relative flex flex-col justify-between gap-3 rounded-xl border border-border/80 bg-card p-4 text-card-foreground shadow-xs transition-all duration-150 hover:-translate-y-0.5 hover:border-primary/45 hover:bg-accent/35 hover:shadow-md focus-visible:outline-2 focus-visible:outline-ring">
      <div class="flex items-start justify-between gap-3">
       <span class={['grid size-10 shrink-0 place-items-center rounded-xl ring-1 ring-inset transition-transform duration-150 group-hover:scale-105', iconTone]}>
        <item.icon class="size-5"/>
       </span>
       <ArrowUpRight class="size-4 shrink-0 text-muted-foreground/60 transition-all duration-150 group-hover:translate-x-0.5 group-hover:-translate-y-0.5 group-hover:text-foreground"/>
      </div>
      <div class="min-w-0">
       <span class="block text-sm font-semibold tracking-tight">{item.label}</span>
       {#if item.about}<span class="mt-1 line-clamp-2 block text-xs leading-relaxed text-muted-foreground">{item.about}</span>{/if}
      </div>
     </a>
    {/each}
   </div>
  </section>
 {/each}
</div>
