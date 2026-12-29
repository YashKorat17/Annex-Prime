<script lang="ts">
 import { Button } from '$lib/components/ui/button';
 import { apps } from '$lib/menu';
 import type { User } from '$lib/types';
 // /apps (More apps in the sidebar): the pages the sidebar leaves out, as small buttons of an icon and a name, category by category
 // (menu.ts). Each category's icons have a colour of their own, so the eye finds it again.
 let { user }: { user: User } = $props();
 let sections = $derived(apps(user));
 const tones: Record<string, string> = {
  Sales: 'text-blue-600 dark:text-blue-300', Stock: 'text-amber-600 dark:text-amber-300', 'Design and making': 'text-rose-600 dark:text-rose-300',
  Work: 'text-orange-600 dark:text-orange-300', Planning: 'text-indigo-600 dark:text-indigo-300', Insights: 'text-violet-600 dark:text-violet-300',
  'Files and printing': 'text-sky-600 dark:text-sky-300', Business: 'text-emerald-600 dark:text-emerald-300',
 };
</script>
<div class="grid gap-4">
 <h2 class="rise text-3xl font-semibold tracking-tight">More apps</h2>
 <div class="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
  {#each sections as s,n (s.title)}
   <section class="rise grid content-start gap-3 rounded-2xl bg-muted p-4" style:--n={n+1} aria-label={s.title}>
    <h3 class="text-sm font-semibold">{s.title}</h3>
    <div class="flex flex-wrap gap-1.5">
     {#each s.items as item (item.href)}
      <Button variant="outline" size="sm" class="border-transparent hover:bg-background" href={item.href} title={item.about}><item.icon data-icon="inline-start" class={tones[s.title]}/>{item.label}</Button>
     {/each}
    </div>
   </section>
  {/each}
 </div>
</div>
