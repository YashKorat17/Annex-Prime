<script lang="ts">
 import { workShown } from '$lib/rateunit.svelte';
 import * as Table from '$lib/components/ui/table';
 import { PlayCircle, CircleCheck, RotateCcw, Trash2, Pencil, Plus, ChevronDown, ChevronRight } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Badge } from '$lib/components/ui/badge';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import EmployeePicks from './EmployeePicks.svelte';
 import ProcessEdit from './ProcessEdit.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { money, grams, dateLabel, inMetal, processStatuses, processTemplate, rateText, selfCustomer, stepEmployees, stepFigures, workBilled, workUnits, workDetail, type ERPRecord, type Process, type ProcessStatus, processDot as dot, profitTone as signed } from '$lib/types';
 // One step of a process, on the process's page: its place, template, rates and status, and its group, the employees it is given to (one
 // step, several hands), each with the works they saved on it: what those did, what they come to, what the customer pays for them and the
 // profit. Chips add or take off a group's employees at once; Add work opens a new work for that employee on this step, its rate filled
 // from the step's.
 let { store, product, step, place, works, writable, worksWritable }: { store: WorkspaceStore; product: ERPRecord; step: Process; place: number; works: ERPRecord[]; writable: boolean; worksWritable: boolean } = $props();
 let busy = $state(false); let editing = $state<Process | null>(null); let removing = $state(false); let open = $state<Record<string, boolean>>({});
 let f = $derived(stepFigures(store.company, step, works));
 let tpl = $derived(processTemplate(store.company, step));
 let own = $derived(step.customerId === selfCustomer);
 let group = $derived(stepEmployees(step));
 let employees = $derived(store.records.filter(r => r.kind === 'employees' && (inMetal(r, product.metal) || group.includes(r.id))));
 // Every hand on the step: its group first, then anyone else with a work on it, each with their works added up.
 let hands = $derived([...new Set([...group, ...works.map(w => w.customerId)])].map(id => {
  const mine = works.filter(w => w.customerId === id).sort((a, b) => b.date.localeCompare(a.date));
  const billed = mine.reduce((s, w) => s + workBilled(store.company, step, w, works), 0), amount = mine.reduce((s, w) => s + w.amountPaise, 0);
  return { id, name: employees.find(e => e.id === id)?.name ?? mine[0]?.customerName ?? 'A removed employee', inGroup: group.includes(id), works: mine, mg: mine.reduce((s, w) => s + workUnits(w).mg, 0), pcs: mine.reduce((s, w) => s + workUnits(w).pcs, 0), amount, billed, profit: billed - amount };
 }));
 async function run(call: Promise<{ message: string }>) { busy = true; try { toast.success((await call).message); } catch (e) { toast.error((e as Error).message); } finally { busy = false; } }
 const setStatus = (status: ProcessStatus) => { if (step.status !== status) void run(store.setProcess(product, step.id, status)); };
 const setGroup = (ids: string[]) => void run(store.changeProcess(product, step.id, { employeeIds: ids }));
 async function remove() { await run(store.removeProcess(product, step.id)); removing = false; }
 const addHref = (id: string) => `/works/new?${new URLSearchParams({ employee: id, product: product.id, process: step.id, ...(step.templateId ? { template: step.templateId } : {}) })}`;
</script>
<article class="overflow-hidden rounded-lg border bg-white">
 <header class="flex flex-wrap items-start justify-between gap-3 border-b p-4">
  <div class="min-w-0">
   <div class="flex flex-wrap items-center gap-2"><span class={['size-2.5 shrink-0 rounded-full', dot[step.status]]}></span><span class="font-mono text-xs text-muted-foreground">Step {place} · {step.code}</span>{#if tpl}<Badge variant="secondary">{tpl.name}</Badge>{:else}<span class="label">No template · a price for the step</span>{/if}</div>
   <h3 class="mt-0.5 text-lg font-semibold">{step.name}</h3>
   <p class="label tabular-nums">{own ? 'Worth' : 'Customer'} {rateText(f.basis, step.ratePaise, step.pieceRatePaise)}</p>
   {#if step.status === 'done'}<p class="label">{step.completedAt ? `Done ${dateLabel(step.completedAt.slice(0, 10))}` : 'Done'}{#if works.find(w => w.id === step.workId)} · by work <a class="hover:underline" href={`/works/${step.workId}`}>{works.find(w => w.id === step.workId)?.code}</a>{/if}</p>{/if}
  </div>
  {#if writable}<div class="no-print flex flex-wrap items-center gap-1">
   <NativeSelect size="sm" aria-label={`Status of ${step.name}`} value={step.status} disabled={busy} onchange={e => setStatus(e.currentTarget.value as ProcessStatus)}>{#each Object.entries(processStatuses) as [value, label] (value)}<option {value}>{label}</option>{/each}</NativeSelect>
   {#if step.status === 'pending'}<Button variant="ghost" size="sm" class="text-amber-700" disabled={busy} onclick={() => setStatus('in-process')}><PlayCircle data-icon="inline-start"/>Start</Button>{/if}
   {#if step.status !== 'done'}<Button variant="ghost" size="sm" class="text-emerald-700" disabled={busy} onclick={() => setStatus('done')}><CircleCheck data-icon="inline-start"/>Done</Button>
   {:else}<Button variant="ghost" size="sm" disabled={busy} onclick={() => setStatus('in-process')}><RotateCcw data-icon="inline-start"/>Reopen</Button>{/if}
   <Button variant="ghost" size="icon-sm" aria-label={`Edit ${step.name}`} title="Customer, employees, rates and template" disabled={busy} onclick={() => editing = step}><Pencil/></Button>
   <Button variant="ghost" size="icon-sm" class="text-destructive" aria-label={`Delete ${step.name}`} disabled={busy} onclick={() => removing = true}><Trash2/></Button>
  </div>{:else}<span class="label">{processStatuses[step.status]}</span>{/if}
 </header>
 <dl class="grid grid-cols-3 divide-x border-b text-sm">
  <div class="px-4 py-2.5"><dt class="label">{own ? 'Worth (nobody pays)' : 'Customer pays'}</dt><dd class="font-semibold tabular-nums">{money(own ? f.valuePaise : f.billedPaise)}</dd></div>
  <div class="px-4 py-2.5"><dt class="label">{f.planned && f.costPaise ? 'Works cost (planned)' : 'Works cost'}</dt><dd class="font-semibold tabular-nums">{money(f.costPaise)}</dd></div>
  <div class="px-4 py-2.5"><dt class="label">Actual profit</dt><dd class={['font-semibold tabular-nums', signed(f.profitPaise)]}>{f.billedPaise || f.costPaise ? money(f.profitPaise) : '—'}</dd></div>
 </dl>
 <div class="grid gap-3 p-4">
  <div class="flex flex-wrap items-center justify-between gap-2"><h4 class="text-sm font-semibold">Group <span class="label font-normal">· {group.length} employee{group.length === 1 ? '' : 's'} given this step</span></h4>
   <EmployeePicks {employees} value={group} label={`${step.name}'s group`} compact disabled={!writable || busy} onchange={setGroup}/></div>
  {#if hands.length}<div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th class="w-8"></th><th>Employee</th><th class="num">Works</th><th class="num">Weight</th><th class="num">Pieces</th><th class="num">Works amount</th><th class="num">{own ? 'Worth' : 'Customer pays'}</th><th class="num">Profit</th>{#if worksWritable}<th class="no-print"></th>{/if}</tr></thead><tbody>
   {#each hands as h (h.id)}
    <tr>
     <td>{#if h.works.length}<Button variant="ghost" size="icon-sm" aria-expanded={!!open[h.id]} aria-label={`${open[h.id] ? 'Hide' : 'Show'} the works of ${h.name}`} onclick={() => open[h.id] = !open[h.id]}>{#if open[h.id]}<ChevronDown/>{:else}<ChevronRight/>{/if}</Button>{/if}</td>
     <td><a class="font-medium hover:underline" href={`/employees/${h.id}`}>{h.name}</a>{#if !h.inGroup}<span class="label block">Worked on it, not in the group</span>{/if}</td>
     <td class="num">{h.works.length}</td><td class="num">{h.mg ? grams(h.mg) : '—'}</td><td class="num">{h.pcs ? h.pcs.toLocaleString('en-IN') : '—'}</td>
     <td class="num font-medium">{money(h.amount)}</td><td class="num">{money(own ? h.works.reduce((s, w) => s + workBilled(store.company, { ...step, customerId: '' }, w, works), 0) : h.billed)}</td>
     <td class={['num font-medium', signed(h.profit)]}>{h.works.length ? money(h.profit) : '—'}</td>
     {#if worksWritable}<td class="no-print text-right">{#if step.status !== 'done'}<Button variant="outline" size="sm" href={addHref(h.id)} title={`A new work by ${h.name} on ${step.name}, its rate from the step`}><Plus data-icon="inline-start"/>Add work</Button>{/if}</td>{/if}
    </tr>
    {#if open[h.id]}{#each h.works as w (w.id)}{const billed=$derived(workBilled(store.company,step,w,works))}<tr class="bg-muted/40 text-sm">
     <td></td><td><a class="font-medium hover:underline" href={`/works/${w.id}`}>{w.code}</a><span class="label block">{dateLabel(w.date)}{workDetail(w, workShown) ? ` · ${workDetail(w, workShown)}` : ''}</span></td>
     <td></td><td class="num">{workUnits(w).mg ? grams(workUnits(w).mg) : '—'}</td><td class="num">{workUnits(w).pcs || '—'}</td>
     <td class="num">{money(w.amountPaise)}</td><td class="num">{own ? '—' : money(billed)}</td><td class={['num', signed(billed - w.amountPaise)]}>{money(billed - w.amountPaise)}</td>{#if worksWritable}<td></td>{/if}
    </tr>{/each}{/if}
   {/each}
  </tbody></Table.Root></div>
  {:else}<p class="label rounded-md border border-dashed px-3 py-4 text-center">Not given to anyone yet. {writable ? 'Add employees to its group above; ' : ''}a work linked to this step adds its employee too.</p>{/if}
 </div>
</article>
<ProcessEdit {store} {product} bind:step={editing}/>
<Dialog.Root bind:open={removing}><Dialog.Content class="sm:max-w-md">
 <Dialog.Header><Dialog.Title>Delete step {step.name}?</Dialog.Title><Dialog.Description>It comes off {product.name}. {works.length ? `Its ${works.length} work${works.length === 1 ? '' : 's'} keep their figures and lose the link.` : ''}</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="ghost" onclick={() => removing = false}>Keep</Button><Button variant="destructive" disabled={busy} onclick={remove}>{busy ? 'Deleting…' : 'Delete'}</Button></div>
</Dialog.Content></Dialog.Root>
