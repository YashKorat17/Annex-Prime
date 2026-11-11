<script lang="ts">
 import { untrack } from 'svelte';
 import { ArrowLeft, Check, CircleDot, ListOrdered, Network, Pencil, Plus, Trash2, Wrench, Workflow } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import ProcessCanvas from './ProcessCanvas.svelte';
 import ProcessStepCard from './ProcessStepCard.svelte';
 import ProcessJob from './ProcessJob.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { go } from '$lib/router.svelte';
 import { money, grams, dateLabel, processHref, processJobs, processRows, processStatuses, processTemplate, selfCustomer, selfLabel, stepEmployees, workBilled, workUnits, worksByStep, type Process, type ProcessJob as Job } from '$lib/types';
 // One process on a page of its own (/processes/<product>/<customer|self|stock>): a product made for one customer through steps.
 // On top, the process itself (what it is, for whom, how far it got) with what it actually comes to; under it the steps as a pipeline,
 // one picked at a time. Three views below: Steps (the steps in order beside the picked step's group and works), Tree (the canvas from
 // the customer through their processes and this one's steps to the employees who handle each) and Works (every work linked to it).
 // Edit changes the whole process at once (customer, steps, groups, rates), Add steps puts more on it, Delete takes every step off
 // (works keep their figures).
 let { store, productId, customer, writable, worksWritable }: { store: WorkspaceStore; productId: string; customer: string; writable: boolean; worksWritable: boolean } = $props();
 let customerId = $derived(customer === 'stock' ? '' : customer);
 let product = $derived(store.records.find(r => r.kind === 'products' && r.id === productId));
 // A process of another metal's product switches the app to that metal, as opening a record does.
 $effect(() => { const m = product?.metal; if (m && m !== untrack(() => store.metal)) store.setMetal(m); });
 let job = $derived(product ? processJobs(processRows([product]).filter(x => (x.step.customerId ?? '') === customerId), store.company, store.records)[0] : undefined);
 // The customer's processes for the canvas, this one among them; stock is every product's, so it shows only this one.
 let jobs = $derived(customerId ? processJobs(processRows(store.records).filter(x => (x.step.customerId ?? '') === customerId && x.product.metal === product?.metal), store.company, store.records) : job ? [job] : []);
 let party = $derived(customerId && customerId !== selfCustomer ? store.records.find(r => r.kind === 'customers' && r.id === customerId) : undefined);
 let own = $derived(customerId === selfCustomer);
 let byStep = $derived(worksByStep(store.records));
 let editing = $state(false); let adding = $state(false); let deleting = $state(false); let busy = $state(false);
 let edited = $state<Job | undefined>();
 // The view below the pipeline, and the step picked on it: by default the one being worked on (the first not done), else the last.
 type View = 'steps' | 'tree' | 'works';
 let view = $state<View>('steps'); let picked = $state('');
 let current = $derived(job ? job.steps.find(s => s.id === picked) ?? job.steps.find(s => s.status !== 'done') ?? job.steps.at(-1) : undefined);
 let pct = $derived(job && job.steps.length ? Math.round(job.done / job.steps.length * 100) : 0);
 let margin = $derived(job && job.totalPaise > 0 ? Math.round(job.profitPaise / job.totalPaise * 1000) / 10 : null);
 // Every work linked to the process, newest first, with its step and what it earns.
 let works = $derived(job ? job.steps.flatMap(step => { const all = byStep.get(step.id) ?? []; return all.map(w => { const billed = own ? 0 : workBilled(store.company, step, w, all); return { w, step, billed, profit: billed - w.amountPaise, units: workUnits(w) }; }); }).sort((a, b) => b.w.date.localeCompare(a.w.date) || b.w.code.localeCompare(a.w.code)) : []);
 let worksTotal = $derived(works.reduce((t, x) => ({ mg: t.mg + x.units.mg, pcs: t.pcs + x.units.pcs, amount: t.amount + x.w.amountPaise, billed: t.billed + x.billed, profit: t.profit + x.profit }), { mg: 0, pcs: 0, amount: 0, billed: 0, profit: 0 }));
 function edit() { edited = job; editing = true; }
 async function remove() {
  if (!product) return; busy = true;
  try { toast.success((await store.saveJob(product, customerId, [])).message); deleting = false; go('/processes'); } catch (e) { toast.error((e as Error).message); } finally { busy = false; }
 }
 const workHref = (j: Job, step: Process, employee: string) => `/works/new?${new URLSearchParams({ employee, product: j.product.id, process: step.id, ...(step.templateId ? { template: step.templateId } : {}) })}`;
 const place = (p: Process) => (product?.processes ?? []).findIndex(x => x.id === p.id) + 1;
 const employeeName = (id: string) => store.records.find(r => r.kind === 'employees' && r.id === id)?.name ?? '';
 const signed = (paise: number) => paise < 0 ? 'text-red-700' : 'text-emerald-700';
 // Whole class names, so Tailwind finds them.
 const pill: Record<string, string> = { pending: 'bg-muted text-muted-foreground', 'in-process': 'bg-amber-500/15 text-amber-700', done: 'bg-emerald-500/15 text-emerald-700' };
 const bullet: Record<string, string> = { pending: 'border-muted-foreground/30 bg-white text-muted-foreground', 'in-process': 'border-amber-500 bg-amber-50 text-amber-700', done: 'border-emerald-500 bg-emerald-500 text-white' };
 const dot: Record<string, string> = { pending: 'bg-muted-foreground/40', 'in-process': 'bg-amber-500', done: 'bg-emerald-500' };
 const views: [View, string, typeof ListOrdered][] = [['steps', 'Steps', ListOrdered], ['tree', 'Tree', Network], ['works', 'Works', Wrench]];
</script>
<div class="grid gap-4">
 <Button variant="ghost" size="sm" class="no-print justify-self-start" href="/processes"><ArrowLeft data-icon="inline-start"/>Processes</Button>
 {#if !product || !job}
  <div class="grid justify-items-center gap-3 rounded-lg border bg-white py-16 text-center"><Workflow class="text-muted-foreground size-6"/><p class="font-medium">{product ? `${product.name} has no process for this customer.` : 'This process was not found. Its product may have been deleted.'}</p><Button variant="outline" href="/processes">Back to processes</Button></div>
 {:else}
  <!-- The process: what it is, for whom, how far it got and what it comes to. -->
  <section class="overflow-hidden rounded-xl border bg-white">
   <div class="flex flex-wrap items-start gap-4 p-4 sm:p-5">
    <div class="grid size-12 shrink-0 place-items-center rounded-lg bg-black text-white"><Workflow class="size-6"/></div>
    <div class="min-w-0 flex-1">
     <div class="flex flex-wrap items-center gap-2"><h2 class="text-xl font-semibold">{job.name}</h2><span class={['rounded-full px-2 py-0.5 text-xs font-medium', pill[job.status]]}>{processStatuses[job.status]}</span></div>
     <p class="label mt-0.5"><a class="hover:underline" href={`/products/${product.id}`}>{job.name !== product.name ? `${product.name} · ` : ''}{product.code}</a> · {#if party}for <a class="font-medium text-foreground hover:underline" href={`/customers/${party.id}`}>{party.name}</a>{:else if own}{selfLabel}: the company's own work{:else if customerId}for a removed customer{:else}for stock{/if}</p>
     <div class="mt-3 flex max-w-xl items-center gap-3"><div class="h-2 flex-1 overflow-hidden rounded-full bg-muted"><div class="h-full rounded-full bg-emerald-500 transition-all" style:width={`${pct}%`}></div></div><span class="label whitespace-nowrap tabular-nums">{job.done} of {job.steps.length} done{job.running ? ` · ${job.running} in process` : ''}</span></div>
    </div>
    {#if writable}<div class="no-print flex flex-wrap gap-2 max-sm:w-full">
     <Button variant="outline" size="sm" onclick={edit}><Pencil data-icon="inline-start"/>Edit</Button>
     <Button variant="outline" size="sm" onclick={() => adding = true}><Plus data-icon="inline-start"/>Add steps</Button>
     <Button variant="ghost" size="icon-sm" class="text-destructive" aria-label="Delete this process" title="Delete this process" onclick={() => deleting = true}><Trash2/></Button>
    </div>{/if}
   </div>
   <dl class="grid grid-cols-2 border-t bg-muted/30 sm:grid-cols-4 sm:divide-x">
    {#each [[own ? 'Worth' : 'Customer pays', own ? '—' : money(job.totalPaise), own ? 'The company’s own work' : `${money(job.donePaise)} on finished steps`, ''], ['Works cost', money(job.costPaise), `${job.works} work${job.works === 1 ? '' : 's'} · ${job.employees.length} employee${job.employees.length === 1 ? '' : 's'}`, ''], ['Actual profit', money(job.profitPaise), 'Customer pays less the works', signed(job.profitPaise)], ['Margin', margin === null ? '—' : `${margin}%`, 'Of what the customer pays', margin === null ? '' : signed(job.profitPaise)]] as [label, big, small, tone] (label)}
     <div class="px-4 py-3 max-sm:odd:border-r max-sm:[&:nth-child(-n+2)]:border-b sm:px-5"><dt class="label">{label}</dt><dd class={['text-lg font-semibold tabular-nums', tone]}>{big}</dd><dd class="label truncate">{small}</dd></div>
    {/each}
   </dl>
  </section>

  <!-- The steps as a pipeline: pick one to see it below. -->
  <nav class="no-print overflow-x-auto rounded-xl border bg-white px-2 py-3" aria-label="Steps of this process">
   <ol class="flex min-w-max items-start">
    {#each job.steps as s, i (s.id)}{@const f=job.figures.get(s.id)}
     <li class="flex items-start">
      <button type="button" class={['group grid w-36 justify-items-center gap-1 rounded-lg px-2 py-1.5 text-center hover:bg-muted/60', current?.id === s.id && 'bg-muted']} aria-current={current?.id === s.id ? 'step' : undefined} onclick={() => { picked = s.id; view = 'steps'; }}>
       <span class={['grid size-8 place-items-center rounded-full border-2 text-sm font-semibold', bullet[s.status], current?.id === s.id && 'ring-2 ring-black/70 ring-offset-2']}>{#if s.status === 'done'}<Check class="size-4"/>{:else if s.status === 'in-process'}<CircleDot class="size-4"/>{:else}{i + 1}{/if}</span>
       <span class="w-full truncate text-sm font-medium" title={s.name}>{s.name}</span>
       <span class="label w-full truncate text-[11px]">{processTemplate(store.company, s)?.name ?? processStatuses[s.status]}</span>
       {#if f && (f.billedPaise || f.costPaise)}<span class={['text-[11px] font-medium tabular-nums', signed(f.profitPaise)]}>{money(f.profitPaise)}</span>{/if}
      </button>
      {#if i < job.steps.length - 1}<span class={['mt-[1.375rem] h-0.5 w-6 shrink-0 rounded-full sm:w-10', s.status === 'done' ? 'bg-emerald-500' : 'bg-border']} aria-hidden="true"></span>{/if}
     </li>
    {/each}
   </ol>
  </nav>

  <div class="no-print flex flex-wrap items-center justify-between gap-2">
   <div class="flex rounded-lg border bg-white p-0.5" role="tablist" aria-label="Views of this process">
    {#each views as [value, label, Icon] (value)}<button type="button" role="tab" aria-selected={view === value} class={['flex items-center gap-1.5 rounded-md px-3 py-1.5 text-sm font-medium', view === value ? 'bg-black text-white' : 'text-muted-foreground hover:bg-muted hover:text-black']} onclick={() => view = value}><Icon class="size-4"/>{label}{#if value === 'works'}<span class="tabular-nums opacity-70">{works.length}</span>{/if}</button>{/each}
   </div>
   <p class="label">{view === 'steps' ? 'A step, its group of employees and their works.' : view === 'tree' ? 'The customer, their processes, these steps and who handles each. Drag to move around.' : 'Every work saved on this process, newest first.'}</p>
  </div>

  {#if view === 'steps'}
   <div class="grid items-start gap-4 lg:grid-cols-[17rem_minmax(0,1fr)]">
    <!-- The steps in order; the picked one opens beside. -->
    <ol class="grid gap-1.5 lg:sticky lg:top-[calc(var(--header-h,3.5rem)+1rem)]">
     {#each job.steps as s, i (s.id)}{@const f=job.figures.get(s.id)}{@const team=stepEmployees(s)}
      <li><button type="button" class={['flex w-full items-start gap-3 rounded-lg border bg-white p-3 text-left hover:border-black/40', current?.id === s.id && 'border-black ring-1 ring-black']} aria-current={current?.id === s.id ? 'step' : undefined} onclick={() => picked = s.id}>
       <span class={['grid size-6 shrink-0 place-items-center rounded-full border-2 text-xs font-semibold', bullet[s.status]]}>{#if s.status === 'done'}<Check class="size-3.5"/>{:else}{i + 1}{/if}</span>
       <span class="min-w-0 flex-1">
        <span class="block truncate font-medium">{s.name}</span>
        <span class="label block truncate">{team.length ? team.map(employeeName).filter(Boolean).join(', ') || `${team.length} employee${team.length === 1 ? '' : 's'}` : 'Not given yet'}</span>
        <span class="mt-1 flex items-center justify-between gap-2 text-xs"><span class="flex items-center gap-1"><span class={['size-1.5 rounded-full', dot[s.status]]}></span>{processStatuses[s.status]}{#if s.status === 'done' && s.completedAt} · {dateLabel(s.completedAt.slice(0, 10))}{/if}</span>{#if f && (f.billedPaise || f.costPaise)}<span class={['font-medium tabular-nums', signed(f.profitPaise)]}>{money(f.profitPaise)}</span>{/if}</span>
       </span>
      </button></li>
     {/each}
     {#if writable}<li><Button variant="outline" class="w-full border-dashed" onclick={() => adding = true}><Plus data-icon="inline-start"/>Add steps</Button></li>{/if}
    </ol>
    {#if current}{#key current.id}<ProcessStepCard {store} {product} step={current} place={place(current)} works={byStep.get(current.id) ?? []} {writable} {worksWritable}/>{/key}{/if}
   </div>
  {:else if view === 'tree'}
   <ProcessCanvas {store} {customerId} {jobs} current={job.key} addWork={worksWritable ? workHref : undefined}/>
  {:else}
   <div class="overflow-x-auto rounded-xl border bg-white px-2"><table class="data-table w-full"><thead><tr><th>Work</th><th>Step</th><th>Employee</th><th class="num">Weight</th><th class="num">Pieces</th><th class="num">Works amount</th><th class="num">{own ? 'Worth' : 'Customer pays'}</th><th class="num">Profit</th></tr></thead><tbody>
    {#each works as x (x.w.id)}
     <tr class="hover:bg-muted/30">
      <td><a class="font-medium hover:underline" href={`/works/${x.w.id}`}>{x.w.code}</a><span class="label block">{dateLabel(x.w.date)}</span></td>
      <td><button type="button" class="hover:underline" onclick={() => { picked = x.step.id; view = 'steps'; }}>{place(x.step)}. {x.step.name}</button></td>
      <td><a class="hover:underline" href={`/employees/${x.w.customerId}`}>{x.w.customerName || employeeName(x.w.customerId) || 'A removed employee'}</a></td>
      <td class="num">{x.units.mg ? grams(x.units.mg) : '—'}</td><td class="num">{x.units.pcs ? x.units.pcs.toLocaleString('en-IN') : '—'}</td>
      <td class="num font-medium">{money(x.w.amountPaise)}</td><td class="num">{own ? '—' : money(x.billed)}</td><td class={['num font-medium', signed(x.profit)]}>{own ? '—' : money(x.profit)}</td>
     </tr>
    {:else}<tr><td colspan="8" class="py-10 text-center"><div class="grid justify-items-center gap-2"><Wrench class="text-muted-foreground size-6"/><p class="label">No works on this process yet. A work saved on one of its steps shows here.</p></div></td></tr>{/each}
   </tbody>{#if works.length}<tfoot><tr class="font-semibold"><td colspan="3">{works.length} work{works.length === 1 ? '' : 's'}</td><td class="num">{worksTotal.mg ? grams(worksTotal.mg) : '—'}</td><td class="num">{worksTotal.pcs ? worksTotal.pcs.toLocaleString('en-IN') : '—'}</td><td class="num">{money(worksTotal.amount)}</td><td class="num">{own ? '—' : money(worksTotal.billed)}</td><td class={['num', signed(worksTotal.profit)]}>{own ? '—' : money(worksTotal.profit)}</td></tr></tfoot>{/if}</table></div>
   {#if works.length}<p class="label">A step on no template is priced once, shared among its works by their amounts.</p>{/if}
  {/if}
 {/if}
</div>
{#if product}
 <!-- Moving the process to another customer moves this page with it. -->
 <ProcessJob {store} bind:open={editing} job={edited} {writable} onsaved={c => { if (c !== customerId) go(processHref(productId, c), true); }}/>
 <ProcessJob {store} bind:open={adding} customer={customerId} product={product.id} {writable}/>
 <Dialog.Root bind:open={deleting}><Dialog.Content class="sm:max-w-md">
  <Dialog.Header><Dialog.Title>Delete this process?</Dialog.Title><Dialog.Description>Its {job?.steps.length ?? 0} step{job?.steps.length === 1 ? '' : 's'} come off {product.name}. {job?.works ? `${job.works} linked work${job.works === 1 ? '' : 's'} keep their figures and lose the link.` : ''}</Dialog.Description></Dialog.Header>
  <div class="flex justify-end gap-2"><Button variant="ghost" onclick={() => deleting = false}>Keep</Button><Button variant="destructive" disabled={busy} onclick={remove}>{busy ? 'Deleting…' : 'Delete process'}</Button></div>
 </Dialog.Content></Dialog.Root>
{/if}
