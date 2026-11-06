<script lang="ts">
 import { ContextMenu } from 'bits-ui';
 import { PlayCircle, CircleCheck, RotateCcw, Trash2, Pencil } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Badge } from '$lib/components/ui/badge';
 import ProcessEdit from './ProcessEdit.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { money, dateLabel, processStatuses, processTemplate, processProfit, selfCustomer, selfLabel, type ERPRecord, type Process, type ProcessStatus } from '$lib/types';
 // Some of one product's steps as a table, as on Annex Enterprise's product page: each step's place in the chain, its template, the customer
 // it is made for and its price, the works that did it and its status. A status changes from its list, the shortcut buttons or a right
 // click; Edit changes the customer, price and template. customer: whether to show the customer (a customer's own page does not).
 let { store, product, steps, writable, empty, customer = true }: { store: WorkspaceStore; product: ERPRecord; steps: Process[]; writable: boolean; empty: string; customer?: boolean } = $props();
 let busy = $state(false); let removing = $state<Process | null>(null); let editing = $state<Process | null>(null);
 const employee = (id: string) => store.records.find(r => r.kind === 'employees' && r.id === id)?.name ?? '';
 const customerOf = (id?: string) => id ? store.records.find(r => r.kind === 'customers' && r.id === id) : undefined;
 // The works that name a step, oldest first.
 const worksOf = (p: Process) => store.records.filter(r => r.kind === 'works' && r.processId === p.id).sort((a, b) => a.date.localeCompare(b.date) || a.createdAt.localeCompare(b.createdAt));
 const place = (p: Process) => (product.processes ?? []).findIndex(x => x.id === p.id) + 1;
 const dot: Record<string, string> = { pending: 'bg-muted-foreground/40', 'in-process': 'bg-amber-500', done: 'bg-emerald-500' };
 async function run(call: Promise<{ message: string }>) { busy = true; try { toast.success((await call).message); } catch (e) { toast.error((e as Error).message); } finally { busy = false; } }
 const setStatus = (p: Process, status: ProcessStatus) => { if (p.status !== status) void run(store.setProcess(product, p.id, status)); };
 async function remove() { if (!removing) return; await run(store.removeProcess(product, removing.id)); removing = null; }
 let columns = $derived(7 + Number(customer) + Number(writable));
</script>
<div class="overflow-x-auto rounded-md border px-2"><table class="data-table w-full"><thead><tr><th>#</th><th>Process</th><th>Template</th>{#if customer}<th>Customer</th>{/if}<th>Employee</th><th class="num">Rates</th><th>Work</th><th>Status</th>{#if writable}<th class="no-print text-right">Actions</th>{/if}</tr></thead><tbody>
 {#each steps as p (p.id)}
  {@const works=worksOf(p)}{@const by=works.find(w=>w.id===p.workId)}{@const tpl=processTemplate(store.company,p)}{@const party=customerOf(p.customerId)}
  <ContextMenu.Root>
   <ContextMenu.Trigger disabled={!writable}>{#snippet child({ props })}<tr {...props} class="hover:bg-muted/30">
    <td class="text-muted-foreground tabular-nums">{place(p)}</td>
    <td class="font-semibold">{#if p.code}<span class="block font-mono text-[10px] font-normal text-muted-foreground">{p.code}</span>{/if}{p.name}</td>
    <td>{#if tpl}<Badge variant="secondary">{tpl.name}</Badge>{:else}<span class="text-muted-foreground">—</span>{/if}</td>
    {#if customer}<td>{#if p.customerId === selfCustomer}<span class="font-medium">{selfLabel}</span>{:else if party}<a class="hover:underline" href={`/customers/${party.id}`}>{party.name}</a>{:else if p.customerId}<span class="text-muted-foreground">A removed customer</span>{:else}<span class="text-muted-foreground">For stock</span>{/if}</td>{/if}
    <td>{#if p.employeeId && employee(p.employeeId)}<a class="hover:underline" href={`/employees/${p.employeeId}`}>{employee(p.employeeId)}</a>{:else}<span class="text-muted-foreground">Not given</span>{/if}</td>
    <td class="num whitespace-nowrap">{#if p.ratePaise || p.employeeRatePaise}<span class="block" title={p.customerId === selfCustomer ? 'What the work is worth' : "Customer's rate"}>{p.customerId === selfCustomer ? 'Worth' : 'Customer'} {money(p.ratePaise ?? 0)}</span><span class="label block" title="Employee's rate">Employee {money(p.employeeRatePaise ?? 0)}</span><span class={['block text-xs font-medium', processProfit(p) < 0 ? 'text-red-700' : 'text-emerald-700']}>{p.customerId === selfCustomer ? 'Cost' : 'Profit'} {money(p.customerId === selfCustomer ? p.employeeRatePaise ?? 0 : processProfit(p))}</span>{:else}<span class="text-muted-foreground">—</span>{/if}</td>
    <td>{#if works.length}{#each works.slice(-3) as w (w.id)}<a class="block hover:underline" href={`/works/${w.id}`}>{w.code} · {w.customerName || employee(w.customerId)} · {dateLabel(w.date)}</a>{/each}
      <span class={['block text-[10px]', works.length > 1 ? 'text-amber-700' : 'text-muted-foreground']}>{works.length > 1 ? `${works.length} work entries (split across workers)` : '1 work entry'}</span>
     {:else}<span class="text-muted-foreground">—</span>{/if}</td>
    <td><div class="flex items-center gap-2"><span class={['size-2.5 shrink-0 rounded-full', dot[p.status]]}></span>
     {#if writable}<select class="select h-8 min-w-36" aria-label={`Status of ${p.name}`} value={p.status} disabled={busy} onchange={e => setStatus(p, e.currentTarget.value as ProcessStatus)}>{#each Object.entries(processStatuses) as [value, label] (value)}<option {value}>{label}</option>{/each}</select>
     {:else}{processStatuses[p.status]}{/if}</div>
     {#if p.status === 'done'}<span class="label mt-1 block">{p.completedAt ? `Done ${dateLabel(p.completedAt.slice(0, 10))}` : 'Done'}{#if by} · via work <a class="hover:underline" href={`/works/${by.id}`}>{by.code}</a>{:else if p.workId} · via a work entry{/if}</span>{/if}</td>
    {#if writable}<td class="no-print"><div class="flex items-center justify-end gap-1">
     {#if p.status === 'pending'}<Button variant="ghost" size="sm" class="text-amber-700" disabled={busy} onclick={() => setStatus(p, 'in-process')}><PlayCircle data-icon="inline-start"/>Start</Button>{/if}
     {#if p.status !== 'done'}<Button variant="ghost" size="sm" class="text-emerald-700" disabled={busy} onclick={() => setStatus(p, 'done')}><CircleCheck data-icon="inline-start"/>Done</Button>
     {:else}<Button variant="ghost" size="sm" disabled={busy} onclick={() => setStatus(p, 'in-process')}><RotateCcw data-icon="inline-start"/>Reopen</Button>{/if}
     <Button variant="ghost" size="icon-sm" aria-label={`Edit ${p.name}`} title="Customer, employee, rates and template" disabled={busy} onclick={() => editing = p}><Pencil/></Button>
     <Button variant="ghost" size="icon-sm" class="text-destructive" aria-label={`Delete ${p.name}`} disabled={busy} onclick={() => removing = p}><Trash2/></Button>
    </div></td>{/if}
   </tr>{/snippet}</ContextMenu.Trigger>
   <ContextMenu.Portal><ContextMenu.Content class="z-50 min-w-48 rounded-md border bg-white p-1 text-sm shadow-md">
    <ContextMenu.Group><ContextMenu.GroupHeading class="px-2 py-1.5 text-xs font-semibold text-muted-foreground">{p.name}</ContextMenu.GroupHeading></ContextMenu.Group>
    <ContextMenu.Separator class="-mx-1 my-1 h-px bg-border"/>
    <ContextMenu.Item class="flex cursor-default items-center gap-2 rounded px-2 py-1.5 outline-none data-highlighted:bg-muted" onSelect={() => setStatus(p, 'in-process')}><PlayCircle class="size-4 text-amber-500"/>Start (in process)</ContextMenu.Item>
    <ContextMenu.Item class="flex cursor-default items-center gap-2 rounded px-2 py-1.5 outline-none data-highlighted:bg-muted" onSelect={() => setStatus(p, 'done')}><CircleCheck class="size-4 text-emerald-500"/>Mark done</ContextMenu.Item>
    <ContextMenu.Item class="flex cursor-default items-center gap-2 rounded px-2 py-1.5 outline-none data-highlighted:bg-muted" onSelect={() => setStatus(p, 'pending')}><RotateCcw class="size-4"/>Set pending</ContextMenu.Item>
    <ContextMenu.Item class="flex cursor-default items-center gap-2 rounded px-2 py-1.5 outline-none data-highlighted:bg-muted" onSelect={() => editing = p}><Pencil class="size-4"/>Customer, employee, rates…</ContextMenu.Item>
    <ContextMenu.Separator class="-mx-1 my-1 h-px bg-border"/>
    <ContextMenu.Item class="flex cursor-default items-center gap-2 rounded px-2 py-1.5 text-destructive outline-none data-highlighted:bg-destructive/10" onSelect={() => removing = p}><Trash2 class="size-4"/>Delete</ContextMenu.Item>
   </ContextMenu.Content></ContextMenu.Portal>
  </ContextMenu.Root>
 {:else}<tr><td colspan={columns} class="label py-8 text-center">{empty}</td></tr>{/each}
</tbody></table></div>
<ProcessEdit {store} {product} bind:step={editing}/>
<Dialog.Root open={!!removing} onOpenChange={o => { if (!o) removing = null; }}><Dialog.Content class="sm:max-w-md">
 <Dialog.Header><Dialog.Title>Delete process {removing?.name}?</Dialog.Title><Dialog.Description>It comes off {product.name}. Works linked to it keep their figures and lose the link.</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="ghost" onclick={() => removing = null}>Keep</Button><Button variant="destructive" disabled={busy} onclick={remove}>{busy ? 'Deleting…' : 'Delete'}</Button></div>
</Dialog.Content></Dialog.Root>
