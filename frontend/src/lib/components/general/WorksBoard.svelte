<script lang="ts">
 import { workShown } from '$lib/rateunit.svelte';
 import * as Table from '$lib/components/ui/table';
 import { ChevronDown, ChevronRight, Eye, Pencil, Plus, Trash2, Hourglass, Merge, PackageCheck, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import * as Tabs from '$lib/components/ui/tabs';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import TableMenu from './TableMenu.svelte';
 import type { MenuList } from '$lib/rowmenu';
 import { workGroup, type PageReply, type WorkGroup, type WorkSum, type WorksSide, type WorksView } from '$lib/listpages.svelte';
 import { money, grams, dateLabel, workCell, workTypes, workDetail, canEdit, canDelete, editLock, deleteLock, processStatuses, processHref, selfCustomer, selfLabel, isCommission, commissionType, type ERPRecord, type Company, type ProcessStatus } from '$lib/types';
 import { pageMemory } from '$lib/router.svelte';
 import { whyNotMerge } from '$lib/mergeworks';
 import { shown as look } from '$lib/shown.svelte';
 import MergeWorks from './MergeWorks.svelte';
 // Works as in Annex Enterprise: a tab for each work template with its type's own columns, and two views. Records: one row a work.
 // Grouped: one row a job (a product made for one customer) and employee, with the entries, weight, pieces and amount added up, opening to
 // the works it holds; Return adds the next work to it with the employee, template and process filled in. Works on no process group by
 // employee alone. Groups are worked out from the works, never stored, so an edit or delete can never leave a stale total.
 // The server works it all out and sends a page of it (works_page.rs): works is what shows over the whole list; rows the page's works, none
 // while they are grouped; total how many works or groups there are; list names the request they answer, less its page; more asks for a part
 // of that same list which the page does not bring by itself.
 // chosen: the works ticked to delete together (by id, so ticks on another page, tab or closed group stay), and chosenWorks those works;
 // tick adds or takes ids, with their rows; removeChosen asks to delete them all, after one confirmation that lists them; merge makes one
 // work of them (MergeWorks), once latest has read them again, as one ticked on another page may have changed since.
 let { works, rows, total, shown, size, list, board = $bindable(), go, ahead = () => {}, more, company, writable, remove, chosen = [], chosenWorks = [], tick = () => {}, removeChosen = () => {}, latest = async () => {}, merge, menu = () => [] }: { works: WorksSide; rows: ERPRecord[]; total: number; shown: number; size: number; list: string; board: WorksView; go: (page: number) => void; ahead?: (page: number) => void; more: (part: Record<string, string>) => Promise<PageReply>; company: Company; writable: boolean; remove: (r: ERPRecord) => void; chosen?: string[]; chosenWorks?: ERPRecord[]; tick?: (ids: string[], on: boolean, rows?: ERPRecord[]) => void; removeChosen?: () => void; latest?: () => Promise<void>; merge?: (ids: string[], date: string) => Promise<{ message: string }>; menu?: (r: ERPRecord) => MenuList } = $props();
 // Come back to (Back), the board stands as it was left: the groups that were open, and how much of each list was shown.
 const memory = pageMemory<{ open: Record<string, boolean>; upTo: Record<string, number> }>('works'), was = memory.was;
 let open = $state<Record<string, boolean>>({ ...was?.open }); let upTo = $state<Record<string, number>>({ ...was?.upTo });
 $effect(() => memory.keep({ open: { ...open }, upTo: { ...upTo } }));
 const pick = (part: Partial<WorksView>) => { Object.assign(board, part); go(1); };
 let templates = $derived(company.workTemplates ?? []);
 const inTab = (r: ERPRecord, id: string) => id === 'all' || (id === commissionType ? isCommission(r) : id === 'none' ? !isCommission(r) && !templates.some(t => t.id === r.templateId) : !isCommission(r) && r.templateId === id);
 let tabs = $derived([
  { id: 'all', label: 'All' }, ...templates.map(t => ({ id: t.id, label: t.name })),
  ...(works.tabs[commissionType] ? [{ id: commissionType, label: 'Commissions' }] : []), ...(works.tabs.none ? [{ id: 'none', label: 'No template' }] : []),
 ].map(t => ({ ...t, count: works.tabs[t.id] ?? 0 })));
 // The works past the first unfinished ones, and those of a group that is open: asked for when they are wanted and again after every change
 // (works), by the name of the group or 'open'. What was drawn stays until the answer comes. They show sixty more at a time.
 const step = 60, most = 1000;
 let extra = $state.raw<Record<string, { list: string; rows: ERPRecord[] }>>({}); const asked: Record<string, { what: string; works: WorksSide }> = {};
 const extraOf = (name: string) => extra[name]?.list === list ? extra[name].rows : undefined;
 let wanted = $derived([...(works.unfinished.total > step && (upTo.open ?? step) > step ? ['open'] : []), ...(works.groups ?? []).filter(g => open[g.key]).map(g => g.key)]);
 $effect(() => {
  const of = list, now = works;
  for (const name of wanted) {
   const limit = String(Math.min(upTo[name] ?? step, most)), what = `${of} ${limit}`;
   if (asked[name]?.what === what && asked[name].works === now) continue;
   const mine = asked[name] = { what, works: now };
   more({ ...(name === 'open' ? { view: 'open' } : { group: name }), page: '1', limit }).then(r => { if (asked[name] === mine) extra = { ...extra, [name]: { list: of, rows: r.data } }; }).catch(e => { if (asked[name] === mine) { delete asked[name]; toast.error((e as Error).message); } });
  }
 });
 // Unfinished works (open: their net weight or pieces not in yet) come first, the latest due first among them; the API works out each one's
 // expected days from the template's finished works (workdue.rs).
 let unfinished = $derived.by(() => { const all = extraOf('open') ?? [], first = works.unfinished.rows; return all.length > first.length ? all : first; });
 const daysTo = (d: string) => Math.round((Date.parse(d) - Date.parse(works.today)) / 86400000);
 const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? '' : 's'}`;
 // Where a work stands against its due date, and how its days were worked out.
 function dueState(r: ERPRecord) {
  // Saved as pending: nothing is posted for it, whatever is filled in, until it is finished.
  if (r.status === 'draft') return { text: 'Pending', tone: 'border-blue-500/40 bg-blue-500/10 text-blue-700' };
  const d = r.job?.due; if (!d) return { text: 'Unfinished', tone: 'border-amber-500/50 bg-amber-500/15 text-amber-800' };
  if (d.late > 0) return { text: `${plural(d.late, 'day')} late`, tone: 'border-red-500/50 bg-red-500/15 text-red-700' };
  const left = works.today ? daysTo(d.dueDate) : d.days;
  return left <= 0 ? { text: 'Due today', tone: 'border-amber-500/50 bg-amber-500/15 text-amber-800' } : { text: `Due in ${plural(left, 'day')}`, tone: 'bg-white' };
 }
 const dueBasis = (r: ERPRecord) => { const d = r.job?.due; if (!d) return ''; const pace = Math.round((d.pace - 1) * 100);
  return `${d.learned ? `learned from ${plural(d.learned, 'finished work')}` : 'the template’s starting days'}${pace ? ` · ${r.customerName || 'this employee'} is usually ${Math.abs(pace)}% ${pace > 0 ? 'slower' : 'faster'}` : ''}`; };
 const templateName = (r: ERPRecord) => templates.find(t => t.id === r.templateId)?.name ?? r.name;
 // A template's tab shows its type's own columns; date, name, comment and amount have places of their own. Other tabs show one Work column.
 // A work's products are left out here (a work can hold many, a line each, which made rows too tall); they show on the work's own page.
 let template = $derived(templates.find(t => t.id === works.template));
 let fields = $derived(template ? (workTypes[template.type]?.fields ?? []).filter(f => !['date', 'name', 'notes', 'amountPaise', 'workItems'].includes(f.key)) : []);
 const show = workShown;
 const align = (type: string) => type === 'grams' || type === 'rupees' ? 'num' : '';
 // Who a step or a group is made for.
 const madeFor = (x: { customerId: string; customer: string }) => x.customerId === selfCustomer ? selfLabel : x.customer;
 const tone = (s?: ProcessStatus) => s === 'done' ? 'border-emerald-500/50 bg-emerald-500/15 text-emerald-700' : s === 'in-process' ? 'border-amber-500/50 bg-amber-500/15 text-amber-800' : 'bg-white';
 // Return: the group's next work, with its employee, its latest work's template and, while that step is open, its process.
 const returnHref = (g: WorkGroup) => `/works/new?${new URLSearchParams({ employee: g.employeeId, ...(g.templateId ? { template: g.templateId } : {}), ...(g.product ? { product: g.product.id } : {}), ...(g.processId ? { process: g.processId } : {}) })}`;
 const span = (g: WorkGroup) => g.first === g.last ? dateLabel(g.last) : `${dateLabel(g.first)} – ${dateLabel(g.last)}`;
 // Right-click a work (long-press on a phone) for its menu: each is marked with its place among all the works on screen.
 let menuRows = $derived([...unfinished, ...rows, ...(works.groups ?? []).flatMap(g => open[g.key] ? extraOf(g.key) ?? [] : [])]);
 let at = $derived(new Map(menuRows.map((x, i) => [x.id, i])));
 // Only works that can be deleted tick; the box of a page or group ticks those of its works that can.
 const deletable = (r: ERPRecord) => writable && canDelete(r);
 let chosenCount = $derived(chosenWorks.length);
 // Why the ticked works cannot be one, said beside the button, as a phone shows no title on a button that is off.
 let apart = $derived(whyNotMerge(chosenWorks)); let mergeOpen = $state(false);
 async function askMerge() { try { await latest(); if (!apart) mergeOpen = true; } catch (e) { toast.error((e as Error).message); } }
 const allTicked = (list: ERPRecord[]) => { const ok = list.filter(deletable); return ok.length > 0 && ok.every(r => chosen.includes(r.id)); };
 const someTicked = (list: ERPRecord[]) => list.some(r => chosen.includes(r.id)) && !allTicked(list);
 const tickAll = (list: ERPRecord[], on: boolean) => { const ok = list.filter(deletable); tick(ok.map(r => r.id), on, ok); };
 // How many of a group's works are ticked, of those on these tabs. A group ticks as a whole: its works are asked for first, however many.
 const here = (r: ERPRecord) => inTab(r, works.template) && (works.employee === 'all' || r.customerId === works.employee);
 let ticked = $derived.by(() => { const n: Record<string, number> = {}; for (const r of chosenWorks) if (here(r)) { const k = workGroup(r); n[k] = (n[k] ?? 0) + 1; } return n; });
 const groupTicked = (g: WorkGroup) => writable && g.loose > 0 && (ticked[g.key] ?? 0) >= g.loose;
 let groups = $derived(works.groups ?? []); let pageTicked = $derived(groups.some(g => g.loose) && groups.every(g => !g.loose || groupTicked(g)));
 async function tickGroups(list: WorkGroup[], on: boolean) {
  const keys = list.filter(g => g.loose).map(g => g.key);
  if (!on) { tick(chosenWorks.filter(r => here(r) && keys.includes(workGroup(r))).map(r => r.id), false); return; }
  try { const all: ERPRecord[] = []; for (let page = 1, count = 1; (page - 1) * most < count; page++) { const r = await more({ group: keys.join(','), page: String(page), limit: String(most) }); all.push(...r.data); count = r.total; } tickAll(all, true); }
  catch (e) { toast.error((e as Error).message); }
 }
</script>
<!-- How many of an employee's works are unfinished, on their tab. -->
{#snippet badge(n: number)}{#if n}<span class="ml-1 grid min-w-5 place-items-center rounded-full bg-amber-500 px-1.5 text-[11px] leading-5 font-semibold text-white tabular-nums" title={`${n} unfinished`} aria-label={`${n} unfinished`}>{n}</span>{/if}{/snippet}
{#snippet job(r: ERPRecord)}{const product=$derived(r.job?.product)}{const step=$derived(r.job?.step)}
 {#if product && step}<a class="font-medium hover:underline" href={`/products/${product.id}`}>{product.name}</a><div class="label">{step.code ? `${step.code} · ` : ''}{step.name}{madeFor(step) ? ` · for ${madeFor(step)}` : ''}</div>
 {:else}<span class="label">—</span>{/if}
{/snippet}
{#snippet profit(billed: number | null | undefined, amount: number)}{#if billed == null}<span class="label">—</span>{:else}<span class={['font-medium', billed - amount < 0 ? 'text-red-700' : 'text-emerald-700']} title={`The customer pays ${money(billed)}`}>{money(billed - amount)}</span>{/if}{/snippet}
{#snippet together(s: WorkSum)}{@render profit(s.earnedPaise || s.billedPaise ? s.billedPaise : null, s.earnedPaise)}{/snippet}
{#snippet status(r: ERPRecord)}{const step=$derived(r.job?.step)}
 {#if r.open}{const s=$derived(dueState(r))}<span class={['mr-1 rounded-full border px-2 py-0.5 text-xs font-medium whitespace-nowrap', s.tone]} title={dueBasis(r)}>{s.text}</span>{/if}
 {#if step}<span class={['rounded-full border px-2 py-0.5 text-xs font-medium whitespace-nowrap', tone(step.status)]}>{processStatuses[step.status]}{step.here ? ' here' : ''}</span>{:else}<span class="label">Not linked</span>{/if}
{/snippet}
{#snippet box(r: ERPRecord)}<Checkbox class="relative z-10" aria-label={`Select ${r.code}`} title={deletable(r) ? 'Select to merge or delete with others' : writable ? deleteLock(r) : 'Your role cannot delete'} disabled={!deletable(r)} checked={chosen.includes(r.id)} onCheckedChange={v => tick([r.id], v, [r])}/>{/snippet}
{#snippet actions(r: ERPRecord)}<div class="flex justify-end gap-0.5">
 <Button variant="ghost" size="icon-sm" href={`/works/${r.id}`} aria-label={`View ${r.code}`} title="View"><Eye/></Button>
 {#if writable && canEdit(r)}<Button variant="ghost" size="icon-sm" href={`/works/${r.id}/edit`} aria-label={`Edit ${r.code}`} title="Edit"><Pencil/></Button>{:else}<Button variant="ghost" size="icon-sm" disabled aria-label={`${r.code} cannot be edited`} title={writable ? editLock(r) : 'Your role cannot edit'}><Pencil/></Button>{/if}
 {#if writable && canDelete(r)}<Button variant="ghost" size="icon-sm" aria-label={`Delete ${r.code}`} title="Delete" onclick={() => remove(r)}><Trash2/></Button>{:else}<Button variant="ghost" size="icon-sm" disabled aria-label={`${r.code} cannot be deleted`} title={writable ? deleteLock(r) : 'Your role cannot delete'}><Trash2/></Button>{/if}
</div>{/snippet}

<TableMenu rows={menuRows} {menu} class="mt-4 grid gap-3">
 {#if unfinished.length}<section class="grid gap-2 rounded-lg border border-amber-500/40 bg-amber-50/60 p-3" aria-label="Unfinished works">
  <div class="flex flex-wrap items-baseline justify-between gap-2"><h2 class="flex items-center gap-2 font-semibold"><Hourglass class="size-4"/>Unfinished works <span class="label tabular-nums">{works.unfinished.total}{works.unfinished.late ? ` · ${works.unfinished.late} late` : ''}{works.unfinished.pending ? ` · ${works.unfinished.pending} pending` : ''}</span></h2><span class="label">Given out and not back: fill in the net weight or pieces when they come back. A pending work counts once it is finished.</span></div>
  <ul class="grid max-h-96 gap-1 overflow-y-auto">{#each unfinished as r (r.id)}{const d=$derived(r.job?.due)}{const s=$derived(dueState(r))}
   <li data-menu={at.get(r.id)} class="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 rounded-md bg-white px-3 py-2 text-sm md:grid-cols-[7rem_minmax(0,1fr)_minmax(0,12rem)_6rem_minmax(0,14rem)_auto_auto]">
    <a class="font-medium hover:underline" href={`/works/${r.id}`}>{r.code}</a>
    <span class="col-start-1 min-w-0 truncate md:col-start-auto"><span class="font-medium">{templateName(r)}</span>{r.customerName ? ` · ${r.customerName}` : ''}</span>
    <span class="label col-start-1 truncate md:col-start-auto">Given {dateLabel(r.date)}</span>
    <span class="col-start-1 tabular-nums md:col-start-auto md:text-right">{grams(r.weightMg)}</span>
    <span class="label col-start-1 md:col-start-auto" title={dueBasis(r)}>{d ? `${plural(d.days, 'day')} · by ${dateLabel(d.dueDate)} · ${dueBasis(r)}` : ''}</span>
    <span class={['col-start-2 row-start-1 justify-self-end rounded-full border px-2 py-0.5 text-xs font-medium whitespace-nowrap md:col-start-auto md:row-start-auto', s.tone]}>{s.text}</span>
    {#if writable && canEdit(r)}<Button class="col-start-2 row-start-2 justify-self-end md:col-start-auto md:row-start-auto" variant="outline" size="sm" href={`/works/${r.id}/edit`} title="Fill in what came back"><PackageCheck data-icon="inline-start"/>Finish</Button>{:else}<span></span>{/if}
   </li>{/each}
   {#if works.unfinished.total > unfinished.length}<li class="justify-self-start">{#if unfinished.length < most}<Button variant="link" size="sm" class="px-0" onclick={() => upTo.open = Math.max(upTo.open ?? step, step) + step}>Show {Math.min(step, works.unfinished.total - unfinished.length)} more</Button>{:else}<span class="label">The {most.toLocaleString('en-IN')} latest due are shown; the list below has them all.</span>{/if}</li>{/if}</ul>
 </section>{/if}
 {#if works.people.length > 1}<Tabs.Root value={board.who} onValueChange={v => { if (v) pick({ who: v }); }} class="no-print min-w-0">
  <Tabs.List class="no-scrollbar w-full justify-start overflow-x-auto" aria-label="Employees">
   <Tabs.Trigger value="all" class="shrink-0">All employees{@render badge(works.open)}</Tabs.Trigger>
   {#each works.people as p (p.id)}<Tabs.Trigger value={p.id} class="shrink-0" title={`${p.count} work${p.count === 1 ? '' : 's'}${p.open ? `, ${p.open} unfinished` : ''}`}>{p.name || 'Employee'}{@render badge(p.open)}</Tabs.Trigger>{/each}
  </Tabs.List>
 </Tabs.Root>{/if}
 <div class="no-print flex flex-wrap items-center justify-between gap-2">
  <Tabs.Root value={board.tab} onValueChange={v => { if (v) pick({ tab: v }); }} class="max-w-full min-w-0">
   <Tabs.List variant="line" class="no-scrollbar w-full justify-start overflow-x-auto" aria-label="Work templates">
    {#each tabs as t (t.id)}<Tabs.Trigger value={t.id} class="shrink-0">{t.label} <span class="label tabular-nums">{t.count}</span></Tabs.Trigger>{/each}
   </Tabs.List>
  </Tabs.Root>
  <div class="flex items-center gap-2">
   <ToggleGroup.Root type="single" variant="outline" size="sm" value={board.view} onValueChange={v => { if (v) pick({ view: v as WorksView['view'] }); }} aria-label="View">
    {#each [['records', 'Records'], ['grouped', 'Grouped']] as [v, label] (v)}<ToggleGroup.Item value={v}>{label}</ToggleGroup.Item>{/each}
   </ToggleGroup.Root>
   {#if writable}<Button href={`/works/new?${new URLSearchParams({ ...(template ? { template: template.id } : {}), ...(works.employee !== 'all' ? { employee: works.employee } : {}) })}`}><Plus data-icon="inline-start"/>New {template?.name ?? 'work'}</Button>{/if}
  </div>
 </div>
 {#if writable && chosenCount}<div class="select-bar no-print" role="region" aria-label="Selected works">
  <span class="font-medium">{chosenCount} work{chosenCount === 1 ? '' : 's'} selected</span>
  <span class="label">· {money(chosenWorks.reduce((t, r) => t + r.amountPaise, 0))}</span>
  {#if merge && apart}<span class="label basis-full text-pretty sm:basis-auto">{apart}</span>{/if}
  <div class="ml-auto flex gap-2"><Button variant="ghost" size="sm" onclick={() => tick(chosen, false)}><X data-icon="inline-start"/>Clear</Button>{#if merge}<Button variant="outline" size="sm" disabled={!!apart} title={apart || 'Make one work of these'} onclick={askMerge}><Merge data-icon="inline-start"/>Merge{apart ? '' : ` ${chosenCount}`}</Button>{/if}<Button variant="destructive" size="sm" onclick={removeChosen}><Trash2 data-icon="inline-start"/>Delete {chosenCount}</Button></div>
 </div>{/if}

 {#if !works.groups}
  <!-- Phones: a card a work; wider screens and printing: the table. Only the one that shows is made (shown.svelte.ts). -->
  {#if rows.length && look.cards}<div class="grid gap-2 md:hidden print:hidden">{#each rows as r (r.id)}{const step=$derived(r.job?.step)}
   <article data-menu={at.get(r.id)} class={['record-card', chosen.includes(r.id) && 'ring-2 ring-red-500/60']}>
    <div class="flex items-start justify-between gap-3">{#if writable}<span class="pt-1">{@render box(r)}</span>{/if}<div class="min-w-0 flex-1"><a class="block truncate font-semibold after:absolute after:inset-0 after:rounded-lg" href={`/works/${r.id}`}>{r.code}</a><div class="label truncate">{r.customerName || '—'} · {dateLabel(r.date)}</div></div><div class="shrink-0 text-right font-semibold tabular-nums">{money(r.amountPaise)}</div></div>
    <div class="label truncate">{r.name}{workDetail(r, show) ? ` · ${workDetail(r, show)}` : ''}</div>
    {#if step}<div class="flex min-w-0 items-center gap-2">{@render status(r)}<span class="label truncate">{r.job?.product?.name} · {step.name}</span></div>{/if}
   </article>{/each}</div>{/if}
  {#if look.table || !rows.length}<div class={['overflow-x-auto rounded-lg border px-2', rows.length && 'hidden md:block print:block']}>
   {#if rows.length}<Table.Root class="data-table w-full"><thead><tr>
    {#if writable}<th class="no-print w-8"><Checkbox aria-label="Select every work on this page that can be deleted" disabled={!rows.some(deletable)} checked={allTicked(rows)} indeterminate={someTicked(rows)} onCheckedChange={v => tickAll(rows, !!v)}/></th>{/if}
    <th>Reference</th><th>Date</th><th>Employee</th><th>Job</th>
    {#if template}{#each fields as f (f.key)}<th class={align(f.type)}>{f.label}{f.unit ? ` (${f.unit})` : ''}</th>{/each}{:else}<th>Work</th>{/if}
    <th class="num">Amount</th><th class="num" title="What the customer pays for the work, less its amount">Profit</th><th>Status</th><th class="no-print text-right">Actions</th>
   </tr></thead><tbody>
    {#each rows as r (r.id)}<tr data-menu={at.get(r.id)} class={[chosen.includes(r.id) && 'bg-red-50/60']}>
     {#if writable}<td class="no-print">{@render box(r)}</td>{/if}
     <td><a class="font-medium hover:underline" href={`/works/${r.id}`}>{r.code}</a><div class="label">{r.name}</div></td>
     <td class="whitespace-nowrap">{dateLabel(r.date)}</td>
     <td class="font-medium">{r.customerName || '—'}{#if r.notes}<div class="label max-w-56 truncate font-normal">{r.notes}</div>{/if}</td>
     <td class="min-w-40">{@render job(r)}</td>
     {#if template}{#each fields as f (f.key)}<td class={align(f.type)}>{workCell(r, f, show)}</td>{/each}{:else}<td class="min-w-48">{workDetail(r, show)}</td>{/if}
     <td class="num font-semibold">{money(r.amountPaise)}</td><td class="num">{@render profit(r.job?.billedPaise, r.amountPaise)}</td><td>{@render status(r)}</td><td class="no-print">{@render actions(r)}</td>
    </tr>{/each}
   </tbody></Table.Root>
   {:else}<p class="label px-4 py-12 text-center">No {template?.name ?? ''} works{works.tabs.all ? ' here' : ' yet'}.</p>{/if}
  </div>{/if}
 {:else}
  <p class="label">One row a job and employee: the works one employee hands back on one product made for a customer, added up. Works on no process group by employee.</p>
  <div class="overflow-x-auto rounded-lg border px-2">
   {#if groups.length}<Table.Root class="data-table w-full"><thead><tr>{#if writable}<th class="no-print w-8"><Checkbox aria-label="Select every work in the groups on this page that can be deleted" disabled={!groups.some(g => g.loose)} bind:checked={() => pageTicked, v => void tickGroups(groups, !!v)} indeterminate={!pageTicked && groups.some(g => ticked[g.key])}/></th>{/if}<th class="w-8"></th><th>Job</th><th>Employee</th><th class="num">Entries</th><th class="num">Weight</th><th class="num">Pieces</th><th class="num">Amount</th><th class="num" title="What the customer pays for these works, less their amount">Profit</th><th>Status</th><th class="no-print text-right">Actions</th></tr></thead><tbody>
    {#each groups as g (g.key)}{const inside=$derived(open[g.key] ? extraOf(g.key) : undefined)}
     <tr class={[groupTicked(g) && 'bg-red-50/60']}>
      {#if writable}<td class="no-print"><Checkbox aria-label={`Select the works of this group (${g.count})`} disabled={!g.loose} bind:checked={() => groupTicked(g), v => void tickGroups([g], !!v)} indeterminate={!!ticked[g.key] && !groupTicked(g)}/></td>{/if}
      <td><Button variant="ghost" size="icon-sm" aria-expanded={!!open[g.key]} aria-label={open[g.key] ? 'Close group' : 'Open group'} onclick={() => open[g.key] = !open[g.key]}>{#if open[g.key]}<ChevronDown/>{:else}<ChevronRight/>{/if}</Button></td>
      <td class="min-w-40">{#if g.product}<a class="font-medium hover:underline" href={processHref(g.product.id, g.customerId)} title="Open the process">{g.product.name}</a><div class="label">{g.product.code}{madeFor(g) ? ` · for ${madeFor(g)}` : ''}</div>{:else}<span class="font-medium">No job</span>{/if}<div class="label">{span(g)}</div></td>
      <td class="font-medium">{g.employee || '—'}</td>
      <td class="num">{g.count}</td><td class="num">{grams(g.sum.weightMg)}</td><td class="num">{g.sum.pieces.toLocaleString('en-IN')}</td><td class="num font-semibold">{money(g.sum.amountPaise)}</td><td class="num">{@render together(g.sum)}</td>
      <td><div class="flex flex-wrap gap-1">{#if g.running}<span class={['rounded-full border px-2 py-0.5 text-xs font-medium', tone('in-process')]}>{g.running} in process</span>{/if}{#if g.done}<span class={['rounded-full border px-2 py-0.5 text-xs font-medium', tone('done')]}>{g.done} done</span>{/if}{#if !g.running && !g.done}<span class="label">{g.product ? 'Pending' : 'Not linked'}</span>{/if}</div></td>
      <td class="no-print text-right">{#if writable}<Button variant="outline" size="sm" href={returnHref(g)} title="Add the next work to this group"><Plus data-icon="inline-start"/>Return</Button>{/if}</td>
     </tr>
     {#if open[g.key]}<tr class="bg-muted/40"><td></td>{#if writable}<td></td>{/if}<td colspan="9" class="p-2"><div class="grid gap-1">
      {#if !inside}<span class="label px-3 py-1.5">Loading…</span>{/if}
      {#each inside ?? [] as r (r.id)}<div data-menu={at.get(r.id)} class={['grid items-center gap-3 rounded-md bg-white px-3 py-1.5 text-sm', writable ? 'grid-cols-[1rem_6.5rem_6rem_minmax(0,1fr)_auto_7rem_auto]' : 'grid-cols-[6.5rem_6rem_minmax(0,1fr)_auto_7rem_auto]', chosen.includes(r.id) && 'ring-1 ring-red-500/60']}>
       {#if writable}{@render box(r)}{/if}<span class="label whitespace-nowrap">{dateLabel(r.date)}</span><a class="font-medium hover:underline" href={`/works/${r.id}`}>{r.code}</a>
       <span class="min-w-0 truncate">{r.name}{workDetail(r, show) ? ` · ${workDetail(r, show)}` : ''}{r.notes ? ` · ${r.notes}` : ''}</span>
       {@render status(r)}<span class="num font-semibold">{money(r.amountPaise)}</span>
       {#if writable && canEdit(r)}<Button variant="ghost" size="icon-sm" href={`/works/${r.id}/edit`} aria-label={`Edit ${r.code}`}><Pencil/></Button>{:else}<span></span>{/if}
      </div>{/each}
      {#if inside && g.count > inside.length}{#if inside.length < most}<Button variant="link" size="sm" class="justify-self-start px-3" onclick={() => upTo[g.key] = Math.max(upTo[g.key] ?? step, step) + step}>Show {Math.min(step, g.count - inside.length)} more</Button>{:else}<span class="label px-3 py-1.5">The newest {most.toLocaleString('en-IN')} are shown; Records lists them all.</span>{/if}{/if}
     </div></td></tr>{/if}
    {/each}
   </tbody><tfoot><tr class="font-semibold">{#if writable}<td class="no-print"></td>{/if}<td></td><td>{total} group{total === 1 ? '' : 's'}</td><td></td><td class="num">{works.listed ?? 0}</td>{#if works.sum}<td class="num">{grams(works.sum.weightMg)}</td><td class="num">{works.sum.pieces.toLocaleString('en-IN')}</td><td class="num">{money(works.sum.amountPaise)}</td><td class="num">{@render together(works.sum)}</td>{/if}<td colspan="2"></td></tr></tfoot></Table.Root>
   {:else}<p class="label px-4 py-12 text-center">Nothing to group yet: works you save show up here, added up by job and employee.</p>{/if}
  </div>
 {/if}
 <div class="no-print flex flex-wrap items-center justify-between gap-2"><span class="label">{total ? `${(shown - 1) * size + 1}–${Math.min(shown * size, total)} of ${total} ${works.groups ? 'groups' : 'works'}` : '0 records'}{!works.groups && total ? ` · ${money(works.amountPaise)} in all` : ''}</span><div class="flex gap-2"><Button variant="outline" size="sm" disabled={shown === 1} onpointerenter={() => ahead(shown - 1)} onclick={() => go(shown - 1)}>Previous</Button><Button variant="outline" size="sm" disabled={shown * size >= total} onpointerenter={() => ahead(shown + 1)} onclick={() => go(shown + 1)}>Next</Button></div></div>
</TableMenu>
{#if merge}<MergeWorks bind:open={mergeOpen} works={chosenWorks} {merge} done={() => tick(chosen, false)}/>{/if}
