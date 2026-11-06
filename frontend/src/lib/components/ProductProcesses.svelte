<script lang="ts">
 import { Tabs, ContextMenu } from 'bits-ui';
 import { Plus, GitBranch, Workflow, PlayCircle, CircleCheck, RotateCcw, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Card from '$lib/components/ui/card';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Badge } from '$lib/components/ui/badge';
 import ProcessTree from './ProcessTree.svelte';
 import ProcessTypeQuickAdd from './ProcessTypeQuickAdd.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { money, dateLabel, processStatuses, processProgress, workTypeLabel, type ERPRecord, type Process, type ProcessStatus } from '$lib/types';
 // A product's processes, as in Annex Enterprise's product page: add steps from the process catalogue, see them as a tree, and move each
 // between pending, in process and done from its status, its shortcut buttons or a right click. A work linked to a step (on the work's
 // form) finishes it, or puts it in process when the step is split among workers; the step shows how many works name it.
 let { product, store, writable }: { product: ERPRecord; store: WorkspaceStore; writable: boolean } = $props();
 let processes = $derived(product.processes ?? []);
 let progress = $derived(processProgress(product));
 let unfinished = $derived(processes.filter(p => p.status !== 'done'));
 let finished = $derived(processes.filter(p => p.status === 'done'));
 let tab = $state('unfinished');
 let picked = $state(''); let busy = $state(false); let removing = $state<Process | null>(null);
 const employee = (id: string) => store.records.find(r => r.kind === 'employees' && r.id === id)?.name ?? '';
 // The works that name a step, oldest first.
 const worksOf = (p: Process) => store.records.filter(r => r.kind === 'works' && r.processId === p.id).sort((a, b) => a.date.localeCompare(b.date) || a.createdAt.localeCompare(b.createdAt));
 const dot: Record<string, string> = { pending: 'bg-muted-foreground/40', 'in-process': 'bg-amber-500', done: 'bg-emerald-500' };
 async function run(call: Promise<{ message: string }>) { busy = true; try { toast.success((await call).message); } catch (e) { toast.error((e as Error).message); } finally { busy = false; } }
 async function add() {
  const t = (store.company.processTypes ?? []).find(x => x.name === picked);
  if (!t) { toast.error('Pick a process type to add.'); return; }
  await run(store.addProcess(product, { name: t.name, workType: t.workType }));
  picked = '';
 }
 const setStatus = (p: Process, status: ProcessStatus) => { if (p.status !== status) void run(store.setProcess(product, p.id, status)); };
 async function remove() { if (!removing) return; await run(store.removeProcess(product, removing.id)); removing = null; }
</script>
{#snippet processTable(list: Process[], empty: string)}
 <div class="overflow-x-auto rounded-md border px-2"><table class="data-table w-full"><thead><tr><th>#</th><th>Process</th><th>Work type</th><th>Work</th><th>Status</th>{#if writable}<th class="no-print text-right">Actions</th>{/if}</tr></thead><tbody>
  {#each list as p, i (p.id)}
   {@const works=worksOf(p)}{@const by=works.find(w=>w.id===p.workId)}
   <ContextMenu.Root>
    <ContextMenu.Trigger disabled={!writable}>{#snippet child({ props })}<tr {...props} class="hover:bg-muted/30">
     <td class="text-muted-foreground tabular-nums">{i + 1}</td>
     <td class="font-semibold">{#if p.code}<span class="block font-mono text-[10px] font-normal text-muted-foreground">{p.code}</span>{/if}{p.name}{#if p.ratePaise}<span class="label block font-normal">{money(p.ratePaise)}</span>{/if}</td>
     <td>{#if p.workType}<Badge variant="secondary">{workTypeLabel(p.workType)}</Badge>{:else}<span class="text-muted-foreground">—</span>{/if}</td>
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
      <Button variant="ghost" size="icon-sm" class="text-destructive" aria-label={`Delete ${p.name}`} disabled={busy} onclick={() => removing = p}><Trash2/></Button>
     </div></td>{/if}
    </tr>{/snippet}</ContextMenu.Trigger>
    <ContextMenu.Portal><ContextMenu.Content class="z-50 min-w-48 rounded-md border bg-white p-1 text-sm shadow-md">
     <ContextMenu.Group><ContextMenu.GroupHeading class="px-2 py-1.5 text-xs font-semibold text-muted-foreground">{p.name}</ContextMenu.GroupHeading></ContextMenu.Group>
     <ContextMenu.Separator class="-mx-1 my-1 h-px bg-border"/>
     <ContextMenu.Item class="flex cursor-default items-center gap-2 rounded px-2 py-1.5 outline-none data-highlighted:bg-muted" onSelect={() => setStatus(p, 'in-process')}><PlayCircle class="size-4 text-amber-500"/>Start (in process)</ContextMenu.Item>
     <ContextMenu.Item class="flex cursor-default items-center gap-2 rounded px-2 py-1.5 outline-none data-highlighted:bg-muted" onSelect={() => setStatus(p, 'done')}><CircleCheck class="size-4 text-emerald-500"/>Mark done</ContextMenu.Item>
     <ContextMenu.Item class="flex cursor-default items-center gap-2 rounded px-2 py-1.5 outline-none data-highlighted:bg-muted" onSelect={() => setStatus(p, 'pending')}><RotateCcw class="size-4"/>Set pending</ContextMenu.Item>
     <ContextMenu.Separator class="-mx-1 my-1 h-px bg-border"/>
     <ContextMenu.Item class="flex cursor-default items-center gap-2 rounded px-2 py-1.5 text-destructive outline-none data-highlighted:bg-destructive/10" onSelect={() => removing = p}><Trash2 class="size-4"/>Delete</ContextMenu.Item>
    </ContextMenu.Content></ContextMenu.Portal>
   </ContextMenu.Root>
  {:else}<tr><td colspan={writable ? 6 : 5} class="label py-8 text-center">{empty}</td></tr>{/each}
 </tbody></table></div>
{/snippet}
<section class="grid gap-4">
 <h3 class="flex flex-wrap items-center gap-2 font-medium"><Workflow class="size-4"/>Processes<span class="label font-normal">· {progress.total} process{progress.total === 1 ? '' : 'es'} · {progress.done} done · {progress.running} running</span></h3>
 {#if writable}<Card.Root class="no-print">
  <Card.Header><Card.Title>Add process</Card.Title><Card.Description>Pick from your reusable process catalogue, or add a new type here.</Card.Description></Card.Header>
  <Card.Content><div class="flex flex-col gap-3 sm:flex-row sm:items-end">
   <div class="field flex-1"><span class="label">Process type</span><ProcessTypeQuickAdd {store} {writable} bind:value={picked}/></div>
   <Button disabled={busy || !picked} onclick={add}><Plus data-icon="inline-start"/>Add process</Button>
  </div></Card.Content>
 </Card.Root>{/if}
 <Card.Root>
  <Card.Header><Card.Title class="flex items-center gap-2"><GitBranch class="size-4"/>Process tree</Card.Title><Card.Description>The full making flow of this product, in order, with each step's status and who worked on it.</Card.Description></Card.Header>
  <Card.Content><ProcessTree {processes} {employee} emptyText="No processes yet. Add one from the catalogue above."/></Card.Content>
 </Card.Root>
 <Card.Root>
  <Card.Header><Card.Title>Processes</Card.Title><Card.Description>Set a status from its list, right-click a row, or use the shortcut buttons. A process also finishes when a work linked to it is saved on the Works page.</Card.Description></Card.Header>
  <Card.Content><Tabs.Root bind:value={tab} class="grid gap-3">
   <Tabs.List class="no-print flex gap-1 overflow-x-auto overflow-y-hidden border-b" aria-label="Processes">
    {#each [['unfinished', `Unfinished (${unfinished.length})`], ['finished', `Finished (${finished.length})`]] as [value, label] (value)}<Tabs.Trigger {value} class="-mb-px shrink-0 border-b-2 border-transparent px-3 py-2 text-sm font-medium text-muted-foreground hover:text-black data-[state=active]:border-black data-[state=active]:text-black">{label}</Tabs.Trigger>{/each}
   </Tabs.List>
   <Tabs.Content value="unfinished">{@render processTable(unfinished, processes.length ? 'No unfinished processes: all steps are done.' : 'No processes yet. Add one from the catalogue above.')}</Tabs.Content>
   <Tabs.Content value="finished">{@render processTable(finished, 'No finished processes yet.')}</Tabs.Content>
  </Tabs.Root></Card.Content>
 </Card.Root>
</section>
<Dialog.Root open={!!removing} onOpenChange={o => { if (!o) removing = null; }}><Dialog.Content class="sm:max-w-md">
 <Dialog.Header><Dialog.Title>Delete process {removing?.name}?</Dialog.Title><Dialog.Description>It comes off this product. Works linked to it keep their figures and lose the link.</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="ghost" onclick={() => removing = null}>Keep</Button><Button variant="destructive" disabled={busy} onclick={remove}>{busy ? 'Deleting…' : 'Delete'}</Button></div>
</Dialog.Content></Dialog.Root>
