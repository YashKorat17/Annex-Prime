<script lang="ts">
 import { User, ArrowRight } from '@lucide/svelte';
 import { processStatuses, stepEmployees, type Process } from '$lib/types';
 // Process tree, as in Annex Enterprise: a product's steps left to right in order, each with its code, name, work template (detail), status
 // and who worked on it last. The strip scrolls when the chain is long. employee: the name of an employee by ID.
 let { processes = [], employee = () => '', detail = () => '', emptyText = 'No processes yet.' }: { processes?: Process[]; employee?: (id: string) => string; detail?: (p: Process) => string; emptyText?: string } = $props();
 // Whole class names, so Tailwind finds them.
 const meta: Record<string, { dot: string; ring: string; pill: string }> = {
  pending: { dot: 'bg-muted-foreground/40', ring: 'border-border', pill: 'bg-muted text-muted-foreground' },
  'in-process': { dot: 'bg-amber-500', ring: 'border-amber-500/50', pill: 'bg-amber-500/15 text-amber-700' },
  done: { dot: 'bg-emerald-500', ring: 'border-emerald-500/50', pill: 'bg-emerald-500/15 text-emerald-700' },
 };
 const look = (s?: string) => meta[s ?? 'pending'] ?? meta.pending;
 let done = $derived(processes.filter(p => p.status === 'done').length);
 let pct = $derived(processes.length ? Math.round(done / processes.length * 100) : 0);
</script>
{#if processes.length}
 <div class="grid gap-3">
  <div class="flex items-center justify-between gap-3">
   <p class="label">{done}/{processes.length} steps done</p>
   <div class="h-1.5 w-40 shrink-0 overflow-hidden rounded-full bg-muted"><div class="h-full rounded-full bg-emerald-500 transition-all" style:width={`${pct}%`}></div></div>
  </div>
  <div class="overflow-x-auto pb-2">
   <ol class="flex min-w-min items-stretch">
    {#each processes as p, i (p.id)}{const team=$derived(stepEmployees(p).map(employee).filter(Boolean))}
     <li class="flex items-stretch">
      <div class={['flex w-44 shrink-0 flex-col rounded-2xl border-2 bg-card p-3 shadow-sm', look(p.status).ring]}>
       <div class="flex items-center gap-1.5"><span class={['size-2 shrink-0 rounded-full', look(p.status).dot]}></span><span class="truncate font-mono text-[11px] text-muted-foreground">{p.code || `P${i + 1}`}</span></div>
       <p class="mt-1 truncate text-sm font-semibold" title={p.name}>{p.name}</p>
       <p class="truncate text-xs text-muted-foreground" title={detail(p)}>{detail(p) || 'No template'}</p>
       <span class={['mt-2 w-fit rounded px-1.5 py-0.5 text-[10px] font-medium', look(p.status).pill]}>{processStatuses[p.status] ?? p.status}</span>
       {#if team.length}<div class="mt-1.5 flex items-center gap-1 text-xs text-muted-foreground" title={team.join(', ')}><User class="size-3 shrink-0"/><span class="truncate">{team.length > 1 ? `${team[0]} +${team.length - 1}` : team[0]}</span></div>{/if}
      </div>
      {#if i < processes.length - 1}<div class="flex items-center px-1.5 text-muted-foreground/60" aria-hidden="true"><ArrowRight class="size-4"/></div>{/if}
     </li>
    {/each}
   </ol>
  </div>
 </div>
{:else}<p class="label">{emptyText}</p>{/if}
