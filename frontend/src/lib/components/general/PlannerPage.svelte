<script lang="ts">
 import { fit } from '$lib/fit';
 import { onMount, tick } from 'svelte';
 import { CalendarRange, Plus, Pencil, Trash2, Search, Bell, BellOff, Flag, ChevronDown, ChevronRight, ArrowUp, ArrowDown, X, ExternalLink } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Tabs from '$lib/components/ui/tabs';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Textarea } from '$lib/components/ui/textarea';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { pageMemory, route } from '$lib/router.svelte';
 import { dateLabel, daysUntil, hasFeature, type Planner, type PlannerInput, type Milestone } from '$lib/types';
 // /planner (More apps → Planner, planner.rs): planners, each a name, notes and milestones. A milestone has a name, an optional due date
 // and notes, and is ticked when done. One with a due date and Remind on keeps a reminder in Annex Reminder (remindDays before): saving the
 // planner writes it, ticking the milestone closes it, and marking that reminder done there ticks the milestone here. ?open=<id> opens one.
 let { store, writable }: { store: WorkspaceStore; writable: boolean } = $props();
 const reminding = hasFeature('reminders');
 onMount(() => {
  store.loadPlanners().then(async () => { const id = route.query.get('open'); if (id && store.planners.some(p => p.id === id)) { opened = [...opened, id]; await tick(); document.getElementById(`planner-${id}`)?.scrollIntoView({ block: 'start' }); } }).catch(e => toast.error((e as Error).message));
 });
 type Tab = 'active' | 'done' | 'all';
 const tabs: [Tab, string][] = [['active', 'In progress'], ['done', 'Finished'], ['all', 'All']];
 // Come back to (Back), the page stands as it was left.
 const memory = pageMemory<{ tab: Tab; q: string; opened: string[] }>('planner'), was = memory.was;
 let tab = $state<Tab>(was?.tab ?? 'active'); let q = $state(was?.q ?? ''); let opened = $state<string[]>(was?.opened ?? []);
 $effect(() => memory.keep({ tab, q, opened: [...opened] }));
 const finished = (p: Planner) => p.milestones.length > 0 && p.milestones.every(m => m.done);
 const text = (p: Planner) => `${p.name} ${p.notes ?? ''} ${p.milestones.map(m => `${m.title} ${m.notes ?? ''}`).join(' ')}`.toLowerCase();
 let found = $derived(store.planners.filter(p => q.trim().toLowerCase().split(/\s+/).filter(Boolean).every(w => text(p).includes(w))));
 const inTab = (p: Planner, t: Tab) => t === 'all' || (t === 'done' ? finished(p) : !finished(p));
 let shown = $derived(found.filter(p => inTab(p, tab)));
 const count = (t: Tab) => found.filter(p => inTab(p, t)).length;
 const toggle = (id: string) => opened = opened.includes(id) ? opened.filter(x => x !== id) : [...opened, id];
 // A milestone's place in time: done, overdue, due today, soon (within its remind days, else 7), later, or no date.
 type When = 'done' | 'overdue' | 'today' | 'soon' | 'later' | 'none';
 const when = (m: Milestone): When => { if (m.done) return 'done'; if (!m.dueDate) return 'none'; const d = daysUntil(m.dueDate); return d < 0 ? 'overdue' : d === 0 ? 'today' : d <= Math.max(m.remindDays || 0, 7) ? 'soon' : 'later'; };
 const whenText = (m: Milestone) => { if (m.done) return m.doneOn ? `Done ${dateLabel(m.doneOn)}` : 'Done'; if (!m.dueDate) return 'No date'; const d = daysUntil(m.dueDate); return d < 0 ? `${-d} day${d === -1 ? '' : 's'} overdue` : d === 0 ? 'Due today' : d === 1 ? 'Due tomorrow' : `Due in ${d} days`; };
 const pill: Record<When, string> = { overdue: 'bg-red-500/15 text-red-700', today: 'bg-amber-500/20 text-amber-800', soon: 'bg-amber-500/10 text-amber-700', later: 'bg-muted text-muted-foreground', none: 'bg-muted text-muted-foreground', done: 'bg-emerald-500/15 text-emerald-700' };
 const nextOf = (p: Planner) => p.milestones.filter(m => !m.done && m.dueDate).sort((a, b) => a.dueDate!.localeCompare(b.dueDate!))[0];
 let overdue = $derived(store.planners.flatMap(p => p.milestones).filter(m => when(m) === 'overdue').length);
 let dueWeek = $derived(store.planners.flatMap(p => p.milestones).filter(m => !m.done && m.dueDate && daysUntil(m.dueDate) >= 0 && daysUntil(m.dueDate) <= 7).length);
 let reminded = $derived(store.planners.flatMap(p => p.milestones).filter(m => !m.done && m.remind && m.dueDate).length);
 let tiles = $derived([
  ['In progress', String(store.planners.filter(p => !finished(p)).length), `${store.planners.filter(finished).length} finished`],
  ['Overdue milestones', String(overdue), 'past their due date'],
  ['Due this week', String(dueWeek), 'in the next 7 days'],
  ['Reminded', String(reminded), 'open milestones in Annex Reminder'],
 ]);

 // Add or edit a planner and its milestones; a milestone keeps its id, so its reminder stays the same one.
 type Row = { id?: string; title: string; dueDate: string; remind: boolean; remindDays: number; done: boolean; notes: string; key: number };
 let seq = 0;
 const row = (m?: Milestone): Row => ({ id: m?.id, title: m?.title ?? '', dueDate: m?.dueDate ?? '', remind: m?.remind ?? reminding, remindDays: m?.remindDays ?? 1, done: m?.done ?? false, notes: m?.notes ?? '', key: ++seq });
 let formOpen = $state(false); let editing = $state<Planner | null>(null); let busy = $state(false); let error = $state('');
 let form = $state<{ name: string; notes: string; rows: Row[] }>({ name: '', notes: '', rows: [] });
 function openForm(p?: Planner) { editing = p ?? null; error = ''; form = { name: p?.name ?? '', notes: p?.notes ?? '', rows: p ? p.milestones.map(row) : [row()] }; formOpen = true; }
 function move(i: number, by: number) { const j = i + by; if (j < 0 || j >= form.rows.length) return; const rows = [...form.rows]; [rows[i], rows[j]] = [rows[j], rows[i]]; form.rows = rows; }
 async function save(e: SubmitEvent) {
  e.preventDefault(); error = '';
  const name = form.name.trim();
  if (name.length < 2) { error = 'Name the planner in 2–100 characters.'; return; }
  const rows = form.rows.filter(r => r.title.trim() || r.dueDate || r.notes.trim());
  for (const [i, r] of rows.entries()) {
   if (!r.title.trim()) { error = `Name milestone ${i + 1}.`; return; }
   if (r.remind && reminding && !r.dueDate) { error = `Give ${r.title.trim()} a due date to be reminded of it, or turn its reminder off.`; return; }
  }
  const input: PlannerInput = { name, notes: form.notes.trim(), milestones: rows.map(r => ({ id: r.id, title: r.title.trim(), dueDate: r.dueDate || undefined, remind: reminding && r.remind && !!r.dueDate, remindDays: Number(r.remindDays) || 0, done: r.done, notes: r.notes.trim() || undefined })) };
  busy = true;
  try { const reply = await store.savePlanner(input, editing?.id); toast.success(reply.message); formOpen = false; if (reply.data?.id && !opened.includes(reply.data.id)) opened = [...opened, reply.data.id]; }
  catch (err) { error = (err as Error).message; } finally { busy = false; }
 }
 async function tickIt(p: Planner, m: Milestone, done: boolean) { busy = true; try { toast.success((await store.tickMilestone(p, m.id, done)).message); } catch (err) { toast.error((err as Error).message); } finally { busy = false; } }
 let removing = $state<Planner | null>(null);
 async function remove() { if (!removing) return; const gone = removing; busy = true; removing = null; try { toast.success((await store.deletePlanner(gone)).message); } catch (err) { toast.error((err as Error).message); } finally { busy = false; } }
 const remindOptions: [number, string][] = [[0, 'On the day'], [1, '1 day before'], [2, '2 days before'], [3, '3 days before'], [5, '5 days before'], [7, '7 days before'], [10, '10 days before'], [15, '15 days before'], [30, '30 days before']];
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-start justify-between gap-3">
  <div><h2 class="flex items-center gap-2 text-2xl font-semibold tracking-tight"><CalendarRange class="size-5"/>Planner</h2><p class="label">Plans with milestones, each with its due date. A milestone with a reminder shows in Annex Reminder before it is due; ticking it here, or marking it done there, closes both.</p></div>
  {#if writable}<Button onclick={() => openForm()}><Plus data-icon="inline-start"/>New planner</Button>{/if}
 </div>

 <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
  {#each tiles as [label, big, small] (label)}<div class="rounded-2xl border bg-white p-3 sm:p-4"><div class="label">{label}</div><div {@attach fit} class="mt-1 text-lg font-semibold tabular-nums sm:text-xl">{big}</div><div class="label">{small}</div></div>{/each}
 </div>

 <div class="flex flex-wrap items-center gap-2">
  <Tabs.Root value={tab} onValueChange={v => tab = v as Tab}><Tabs.List aria-label="Planners">{#each tabs as [value, label] (value)}<Tabs.Trigger {value}>{label} ({count(value)})</Tabs.Trigger>{/each}</Tabs.List></Tabs.Root>
  <div class="relative min-w-48 flex-1"><Search class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" aria-label="Search planners" placeholder="Search planner, milestone or note" bind:value={q}/></div>
 </div>

 <ul class="grid gap-3">
  {#each shown as p (p.id)}
   {const done=$derived(p.milestones.filter(m => m.done).length)}{const total=$derived(p.milestones.length)}{const open=$derived(opened.includes(p.id))}{const next=$derived(nextOf(p))}
   <li id={`planner-${p.id}`} class="scroll-mt-20 rounded-2xl border bg-white">
    <div class="flex flex-wrap items-start gap-3 p-3 sm:p-4">
     <button type="button" class="grid size-10 shrink-0 place-items-center rounded-lg bg-muted hover:bg-muted/70" aria-expanded={open} aria-label={open ? `Hide the milestones of ${p.name}` : `Show the milestones of ${p.name}`} onclick={() => toggle(p.id)}>{#if open}<ChevronDown class="size-5"/>{:else}<ChevronRight class="size-5"/>{/if}</button>
     <div class="min-w-0 flex-1">
      <button type="button" class="text-left font-semibold hover:underline" onclick={() => toggle(p.id)}>{p.name}</button>
      <div class="label">{total ? `${done} of ${total} milestone${total === 1 ? '' : 's'} done` : 'No milestones yet'}{#if next} · next: {next.title}, {dateLabel(next.dueDate!)}{/if}</div>
      {#if total}<div class="mt-2 h-1.5 overflow-hidden rounded-full bg-muted" role="progressbar" aria-label={`${p.name} progress`} aria-valuemin={0} aria-valuemax={total} aria-valuenow={done}><div class="h-full rounded-full bg-black transition-[width]" style:width={`${Math.round(done / total * 100)}%`}></div></div>{/if}
      {#if p.notes}<p class="label mt-1 line-clamp-2 whitespace-pre-wrap">{p.notes}</p>{/if}
     </div>
     {#if writable}<span class="flex gap-1"><Button size="icon-sm" variant="ghost" aria-label={`Edit ${p.name}`} disabled={busy} onclick={() => openForm(p)}><Pencil/></Button><Button size="icon-sm" variant="ghost" class="text-destructive" aria-label={`Delete ${p.name}`} disabled={busy} onclick={() => removing = p}><Trash2/></Button></span>{/if}
    </div>
    {#if open}
     <ul class="divide-y border-t">
      {#each p.milestones as m (m.id)}
       {const w=$derived(when(m))}
       <li class="flex flex-wrap items-start gap-3 px-3 py-2.5 sm:px-4">
        <Checkbox class="mt-1" checked={m.done} disabled={!writable || busy} aria-label={`${m.title} done`} onCheckedChange={v => tickIt(p, m, v)}/>
        <div class="min-w-0 flex-1">
         <div class="flex flex-wrap items-center gap-x-2 gap-y-1"><span class={['font-medium', m.done && 'text-muted-foreground line-through']}>{m.title}</span><span class={['rounded px-1.5 py-0.5 text-xs font-medium', pill[w]]}>{whenText(m)}</span></div>
         <div class="label">{m.dueDate ? dateLabel(m.dueDate) : 'No due date'}{#if m.remind && m.dueDate} · <a class="inline-flex items-center gap-1 hover:underline" href="/reminders" title="Shown in Annex Reminder"><Bell class="size-3"/>Reminds {m.remindDays ? `${m.remindDays} day${m.remindDays === 1 ? '' : 's'} before` : 'on the day'}</a>{/if}</div>
         {#if m.notes}<p class="label mt-0.5 whitespace-pre-wrap">{m.notes}</p>{/if}
        </div>
       </li>
      {:else}
       <li class="label px-4 py-4">No milestones yet.{#if writable} <Button variant="link" size="sm" class="h-auto p-0 text-current underline" onclick={() => openForm(p)}>Add some</Button>.{/if}</li>
      {/each}
     </ul>
    {/if}
   </li>
  {:else}
   <li class="grid justify-items-center gap-2 rounded-2xl border bg-white px-4 py-10 text-center"><Flag class="text-muted-foreground size-6"/><p class="label">{store.planners.length ? 'No planners here.' : 'No planners yet. Make one for a collection, a showroom, a festival season or anything with steps and dates.'}</p>{#if writable && !store.planners.length}<Button size="sm" variant="outline" onclick={() => openForm()}><Plus data-icon="inline-start"/>New planner</Button>{/if}</li>
  {/each}
 </ul>
</div>

<Dialog.Root bind:open={formOpen}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl">
 <Dialog.Header><Dialog.Title>{editing ? `Edit ${editing.name}` : 'New planner'}</Dialog.Title><Dialog.Description>Its name and milestones, each with a due date. A milestone with a reminder shows in Annex Reminder before it falls due{reminding ? '' : ' (when your plan has Annex Reminder)'}.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={save}>
  <label class="field"><span class="label">Name</span><Input required maxlength={100} bind:value={form.name} placeholder="Diwali Collection 2026"/></label>
  <label class="field"><span class="label">Notes (optional)</span><Textarea rows={2} maxlength={1000} bind:value={form.notes}/></label>
  <div class="grid gap-2">
   <span class="label">Milestones</span>
   {#each form.rows as r, i (r.key)}
    <div class="grid gap-2 rounded-md border p-3">
     <div class="flex items-center gap-2">
      <Checkbox aria-label={`Milestone ${i + 1} done`} bind:checked={r.done}/>
      <Input class="flex-1" maxlength={120} aria-label={`Milestone ${i + 1} name`} placeholder={`Milestone ${i + 1}, e.g. Designs approved`} bind:value={r.title}/>
      <Button type="button" size="icon-sm" variant="ghost" aria-label={`Move milestone ${i + 1} up`} disabled={i === 0} onclick={() => move(i, -1)}><ArrowUp/></Button>
      <Button type="button" size="icon-sm" variant="ghost" aria-label={`Move milestone ${i + 1} down`} disabled={i === form.rows.length - 1} onclick={() => move(i, 1)}><ArrowDown/></Button>
      <Button type="button" size="icon-sm" variant="ghost" aria-label={`Remove milestone ${i + 1}`} onclick={() => form.rows = form.rows.filter(x => x.key !== r.key)}><X/></Button>
     </div>
     <div class="grid gap-2 sm:grid-cols-3">
      <label class="field"><span class="label">Due on</span><Input type="date" bind:value={r.dueDate}/></label>
      {#if reminding}
       <label class="flex items-center gap-2 self-end pb-2 text-sm"><Checkbox bind:checked={r.remind} disabled={!r.dueDate}/>{#if r.remind && r.dueDate}<Bell class="size-4"/>{:else}<BellOff class="text-muted-foreground size-4"/>{/if}Remind me</label>
       {#if r.remind && r.dueDate}<label class="field"><span class="label">Start reminding</span><NativeSelect class="w-full" bind:value={r.remindDays}>{#each remindOptions as [value, label] (value)}<option {value}>{label}</option>{/each}</NativeSelect></label>{/if}
      {/if}
     </div>
     <Input maxlength={500} aria-label={`Milestone ${i + 1} notes`} placeholder="Notes (optional)" bind:value={r.notes}/>
    </div>
   {/each}
   <Button type="button" variant="outline" class="justify-self-start" onclick={() => form.rows = [...form.rows, row()]}><Plus data-icon="inline-start"/>Add a milestone</Button>
  </div>
  {#if error && formOpen}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
  <Dialog.Footer class="gap-2">{#if editing}<Button type="button" variant="ghost" href="/reminders"><ExternalLink data-icon="inline-start"/>Annex Reminder</Button>{/if}<Button type="button" variant="ghost" onclick={() => formOpen = false}>Cancel</Button><Button type="submit" disabled={busy}>{busy ? 'Saving…' : 'Save'}</Button></Dialog.Footer>
 </form>
</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!removing} onOpenChange={o => { if (!o) removing = null; }}><Dialog.Content class="sm:max-w-md">
 <Dialog.Header><Dialog.Title>Delete {removing?.name}?</Dialog.Title><Dialog.Description>The planner, its milestones and their reminders in Annex Reminder go. The activity log keeps a copy.</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="ghost" onclick={() => removing = null}>Keep</Button><Button variant="destructive" disabled={busy} onclick={remove}>{busy ? 'Deleting…' : 'Delete'}</Button></div>
</Dialog.Content></Dialog.Root>
