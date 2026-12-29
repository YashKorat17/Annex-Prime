<script lang="ts">
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { Plus, ChevronDown, ChevronRight, Search, Workflow, Pencil, ExternalLink, Gem, ListTree } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as Tabs from '$lib/components/ui/tabs';
 import ProcessTree from './ProcessTree.svelte';
 import ProcessSteps from './ProcessSteps.svelte';
 import ProcessJob from './ProcessJob.svelte';
 import TableMenu from './TableMenu.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { pageMemory } from '$lib/router.svelte';
 import { money, processJobs, processStatuses, processTemplate, rateBasis, rateText, selfCustomer, selfLabel, type ProcessRow, type ProcessStatus, type ProcessJob as Job, processPill as pill } from '$lib/types';

 let { store, rows, writable, customer = '' }: { store: WorkspaceStore; rows: ProcessRow[]; writable: boolean; customer?: string } = $props();
 // Come back to (Back), the list stands as it was left.
 const memory = pageMemory<{ tab: 'all' | ProcessStatus; q: string; party: string; opened: string[] }>('process-jobs'), was = memory.was;
 let tab = $state<'all' | ProcessStatus>(was?.tab ?? 'all'); let q = $state(was?.q ?? ''); let party = $state(was?.party ?? 'all');
 let opened = $state<string[]>(was?.opened ?? []);
 $effect(() => memory.keep({ tab, q, party, opened: [...opened] }));
 let adding = $state(false); let addFor = $state<{ customer: string; product: string; job?: Job }>({ customer: '', product: '' });
 const customerName = (id: string) => id === selfCustomer ? selfLabel : store.near.find(r => r.kind === 'customers' && r.id === id)?.name ?? '';
 const employee = (id: string) => store.near.find(r => r.kind === 'employees' && r.id === id)?.name ?? '';
 const detail = (p: { templateId?: string; ratePaise?: number; pieceRatePaise?: number }) => [processTemplate(store.company, p)?.name, p.ratePaise || p.pieceRatePaise ? rateText(rateBasis(store.company, p), p.ratePaise, p.pieceRatePaise) : ''].filter(Boolean).join(' · ');
 let jobs = $derived(processJobs(rows, store.company, store.near));
 let parties = $derived([...new Set(jobs.map(j => j.customerId).filter(id => id && id !== selfCustomer))].map(id => ({ id, name: customerName(id) || 'A removed customer' })).sort((a, b) => a.name.localeCompare(b.name)));

 let found = $derived.by(() => {
  const words = q.trim().toLowerCase().split(/\s+/).filter(Boolean);
  return jobs.filter(j => (party === 'all' || (party === 'stock' ? !j.customerId : j.customerId === party))
   && words.every(w => `${j.name} ${j.product.name} ${j.product.code} ${customerName(j.customerId)} ${j.employees.map(employee).join(' ')} ${j.steps.map(s => `${s.name} ${s.code}`).join(' ')}`.toLowerCase().includes(w)));
 });
 let shown = $derived(tab === 'all' ? found : found.filter(j => j.status === tab));
 const count = (s: 'all' | ProcessStatus) => s === 'all' ? found.length : found.filter(j => j.status === s).length;
 let steps = $derived(found.reduce((n, j) => n + j.steps.length, 0)); let stepsDone = $derived(found.reduce((n, j) => n + j.done, 0));
 let value = $derived(found.reduce((n, j) => n + j.totalPaise, 0)); let valueDone = $derived(found.reduce((n, j) => n + j.donePaise, 0));
 let cost = $derived(found.reduce((n, j) => n + j.costPaise, 0)); let profit = $derived(found.reduce((n, j) => n + j.profitPaise, 0));
 let works = $derived(found.reduce((n, j) => n + j.works, 0));
 const toggle = (j: Job) => opened = opened.includes(j.key) ? opened.filter(k => k !== j.key) : [...opened, j.key];
 function add(j?: Job) { addFor = { customer: j ? j.customerId : customer, product: j?.product.id ?? '' }; adding = true; }
 function edit(j: Job) { addFor = { customer: j.customerId, product: j.product.id, job: j }; adding = true; }
 const team = (j: Job) => j.employees.map(employee).filter(Boolean);
 const tabs: ['all' | ProcessStatus, string][] = [['all', 'All'], ['pending', 'Pending'], ['in-process', 'In process'], ['done', 'Done']];
 // Right-click a job (long-press on a phone): open it, its steps or its product, and change it.
 const menu = (j: Job) => [{ label: 'Open', icon: ExternalLink, href: j.href }, { label: opened.includes(j.key) ? 'Hide steps' : 'Show steps', icon: ListTree, run: () => toggle(j) }, { label: 'View product', icon: Gem, href: `/products/${j.product.id}` }, writable && { label: 'Edit the whole process', icon: Pencil, run: () => edit(j), separator: true }, writable && { label: 'Add steps', icon: Plus, run: () => add(j) }];
 let cols = $derived((customer ? 9 : 10) + Number(writable));
</script>
<div class="grid gap-4">
 <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
  {#each [['Jobs', String(found.length), `${count('done')} done · ${stepsDone} / ${steps} steps`], ['Customers pay', money(value), `${money(valueDone)} of it on finished steps`], ['Works cost', money(cost), `${works} work entr${works === 1 ? 'y' : 'ies'} by employees`], ['Actual profit', money(profit), 'What customers pay less the works']] as [label, big, small] (label)}
   <div class="rounded-2xl border bg-white p-4"><div class="label">{label}</div><div {@attach fit} class={['mt-1 text-xl font-semibold tabular-nums', label === 'Actual profit' && profit < 0 && 'text-red-700']}>{big}</div><div class="label">{small}</div></div>
  {/each}
 </div>
 <div class="flex flex-wrap items-center gap-2">
  <Tabs.Root value={tab} onValueChange={v => tab = v as typeof tab}><Tabs.List aria-label="Jobs by status">{#each tabs as [value, label] (value)}<Tabs.Trigger {value}>{label} ({count(value)})</Tabs.Trigger>{/each}</Tabs.List></Tabs.Root>
  <div class="relative min-w-48 flex-1"><Search class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" aria-label="Search processes" placeholder="Search process name, product, customer, employee or step" bind:value={q}/></div>
  {#if !customer}<NativeSelect class="w-auto" aria-label="Customer" bind:value={party}><option value="all">All customers</option><option value="stock">For stock</option><option value={selfCustomer}>{selfLabel}</option>{#each parties as p (p.id)}<option value={p.id}>{p.name}</option>{/each}</NativeSelect>{/if}
  {#if writable}<Button onclick={() => add()}><Plus data-icon="inline-start"/>New process</Button>{/if}
 </div>
 <TableMenu rows={shown} {menu} class="overflow-x-auto rounded-md border bg-white px-2"><Table.Root class="data-table w-full"><thead><tr><th class="w-8"></th><th>Process</th><th>Product</th>{#if !customer}<th>Customer</th>{/if}<th>Steps</th><th>Employees</th><th class="num">Customer pays</th><th class="num">Works cost</th><th class="num">Profit</th><th>Status</th>{#if writable}<th class="no-print text-right">Actions</th>{/if}</tr></thead><tbody>
  {#each shown as j, i (j.key)}
   {const open=$derived(opened.includes(j.key))}{const pct=$derived(Math.round(j.done/j.steps.length*100))}{const names=$derived(team(j))}
   <tr data-menu={i} class="hover:bg-muted/30">
    <td><Button variant="ghost" size="icon-sm" aria-expanded={open} aria-label={`${open ? 'Hide' : 'Show'} the steps of ${j.name}`} onclick={() => toggle(j)}>{#if open}<ChevronDown/>{:else}<ChevronRight/>{/if}</Button></td>
    <td><a class="font-semibold text-foreground hover:underline" href={j.href} title="Open this process">{j.name}</a></td>
    <td><a class="font-medium hover:underline" href={`/products/${j.product.id}`}>{j.product.name}</a><span class="label block">{j.product.code}</span></td>
    {#if !customer}<td>{#if j.customerId === selfCustomer}<span class="font-medium">{selfLabel}</span>{:else if j.customerId}{#if customerName(j.customerId)}<a class="hover:underline" href={`/customers/${j.customerId}`}>{customerName(j.customerId)}</a>{:else}<span class="text-muted-foreground">A removed customer</span>{/if}{:else}<span class="text-muted-foreground">For stock</span>{/if}</td>{/if}
    <td><div class="flex items-center gap-2"><div class="h-1.5 w-24 shrink-0 overflow-hidden rounded-full bg-muted"><div class="h-full rounded-full bg-emerald-500" style:width={`${pct}%`}></div></div><span class="tabular-nums">{j.done}/{j.steps.length}</span></div>
     <span class="label block max-w-72 truncate" title={j.steps.map(s => s.name).join(' → ')}>{j.steps.map(s => s.name).join(' → ')}</span></td>
    <td class="max-w-48"><span class="block truncate" title={names.join(', ')}>{names.length ? names.join(', ') : '—'}</span>{#if j.works}<span class="label block">{j.works} work{j.works === 1 ? '' : 's'}</span>{/if}</td>
    <td class="num">{j.customerId === selfCustomer ? '—' : money(j.totalPaise)}{#if j.donePaise && j.donePaise !== j.totalPaise}<span class="label block">{money(j.donePaise)} finished</span>{/if}</td>
    <td class="num">{money(j.costPaise)}</td>
    <td class={['num font-medium', j.profitPaise < 0 ? 'text-red-700' : 'text-emerald-700']}>{j.totalPaise || j.costPaise ? money(j.profitPaise) : '—'}</td>
    <td><span class={['rounded px-1.5 py-0.5 text-xs font-medium', pill[j.status]]}>{processStatuses[j.status]}</span></td>
    {#if writable}<td class="no-print"><div class="flex justify-end gap-0.5">
     <Button variant="ghost" size="icon-sm" href={j.href} aria-label={`Open the process of ${j.name}`} title="Open"><ExternalLink/></Button>
     <Button variant="ghost" size="icon-sm" aria-label={`Edit the process of ${j.name}`} title="Edit the whole process" onclick={() => edit(j)}><Pencil/></Button>
     <Button variant="ghost" size="sm" onclick={() => add(j)}><Plus data-icon="inline-start"/>Steps</Button>
    </div></td>{/if}
   </tr>
   {#if open}<tr><td></td><td colspan={cols - 1}><div class="grid gap-3 py-3">
    <ProcessTree processes={j.steps} {employee} {detail}/>
    <ProcessSteps {store} product={j.product} steps={j.steps} {writable} customer={!customer} empty="No steps."/>
   </div></td></tr>{/if}
  {:else}<tr><td colspan={cols} class="py-10 text-center"><div class="grid justify-items-center gap-2"><Workflow class="text-muted-foreground size-6"/><p class="label">{jobs.length ? 'No jobs match.' : customer ? 'No processes for this customer yet.' : 'No processes yet. A process defines making steps (Wax, Diamond, Melting, Filing, Gold) for a product.'}</p>{#if writable && !jobs.length}<Button size="sm" variant="outline" onclick={() => add()}><Plus data-icon="inline-start"/>New process</Button>{/if}</div></td></tr>{/each}
 </tbody></Table.Root></TableMenu>
</div>
<ProcessJob {store} bind:open={adding} customer={addFor.customer} product={addFor.product} job={addFor.job} {writable}/>
