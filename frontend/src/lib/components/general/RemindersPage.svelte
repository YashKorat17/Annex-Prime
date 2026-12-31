<script lang="ts">
 import { fit } from '$lib/fit';
 import { onMount } from 'svelte';
 import { BellRing, Plus, Pencil, Trash2, CircleCheck, RotateCcw, Search, ChevronDown, ChevronRight, HardHat, Receipt, ShoppingCart, House, Landmark, FileText, Zap, CalendarClock, Repeat, ExternalLink, Mail, Send, Wallet, ShoppingBag, Flag, Hammer, Link2, ListTodo, Phone, MessageSquare, Handshake, Truck, BadgeCheck, Cake } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Tabs from '$lib/components/ui/tabs';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import Combobox from './Combobox.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { title as titleCase } from '$lib/validate';
 import { money, dateLabel, today, partyOption, payMethods, settingsOf, reminderTypes, reminderRepeats, reminderUnits, reminderRepeatLabel, reminderParty, reminderState, reminderDue, reminderWhen, ownReminderTypes, taskReminderTypes, isTaskReminder, reminderSourceHref, type Reminder, type ReminderInput, type ReminderType, type ReminderRepeat, type ReminderUnit, type ReminderState } from '$lib/types';
 import { pageMemory } from '$lib/router.svelte';
 // /reminders (More apps → Annex Reminder): salaries, vendor and purchase bills, rent, loan instalments, tax and utility bills the company has
 // to pay, each on its date, once or again and again. Due ones (overdue, today, or within their remind days) come first, also on Overview.
 // Marking one paid ticks the reminder off, moves a repeating one on and files the payment under Expenses (bills, salary, rent and the rest,
 // each as an expense of its type) unless unticked; a party's balance moves only by a payment entered under Payments or Work payments.
 // A reminder can email when it starts reminding, on its due day and once when overdue (from 8 am), and at once with Email now.
 // An order with a due date that reminds, and a planner milestone, keep a reminder here (sourceKind): the order or planner writes its name,
 // date and person, so only when it reminds and its emails change here; Mark done closes it (a milestone's ticks the milestone), files
 // nothing under Expenses, and deleting it turns that record's reminding off.
 // v1.84: a reminder can also be of something to do (a task, call, meeting, renewal, birthday…): it has no amount and is marked done.
 let { store, writable }: { store: WorkspaceStore; writable: boolean } = $props();
 onMount(() => { store.loadReminders().catch(e => toast.error((e as Error).message)); });
 const day = today();
 const icons: Record<ReminderType, typeof Receipt> = { salary: HardHat, bill: Receipt, purchase: ShoppingCart, rent: House, loan: Landmark, tax: FileText, utility: Zap, other: CalendarClock, order: ShoppingBag, milestone: Flag, work: Hammer, task: ListTodo, call: Phone, follow: MessageSquare, meeting: Handshake, delivery: Truck, renewal: BadgeCheck, event: Cake };
 const pill: Record<ReminderState, string> = { overdue: 'bg-red-500/15 text-red-700', today: 'bg-amber-500/20 text-amber-800', soon: 'bg-amber-500/10 text-amber-700', later: 'bg-muted text-muted-foreground', done: 'bg-emerald-500/15 text-emerald-700' };
 type Tab = 'due' | 'upcoming' | 'closed' | 'all';
 const tabs: [Tab, string][] = [['due', 'Due'], ['upcoming', 'Upcoming'], ['closed', 'Closed'], ['all', 'All']];
 // Come back to (Back), the page stands as it was left.
 const memory = pageMemory<{ tab: Tab; type: 'all' | 'payments' | 'todo' | ReminderType; q: string; opened: string[] }>('reminders'), was = memory.was;
 let tab = $state<Tab>(was?.tab ?? 'due'); let type = $state<'all' | 'payments' | 'todo' | ReminderType>(was?.type ?? 'all'); let q = $state(was?.q ?? ''); let opened = $state<string[]>(was?.opened ?? []);
 $effect(() => memory.keep({ tab, type, q, opened: [...opened] }));
 // Something to do, not money: a type of its own, or one an order, a work or a milestone keeps.
 const isTodo = (r: Reminder) => isTaskReminder(r.type) || !!r.sourceKind;
 // Customers and employees load behind the open page: a name shows once they are in, and only then is one missing.
 let listsIn = $derived(store.has(['customers', 'employees']));
 const nameOf = (id?: string) => id ? store.data.records.find(r => r.id === id)?.name ?? (listsIn ? 'A removed record' : '…') : '';
 const text = (r: Reminder) => `${r.title} ${reminderTypes[r.type]} ${nameOf(r.partyId)} ${r.notes ?? ''}`.toLowerCase();
 let found = $derived(store.reminders.filter(r => (type === 'all' || r.type === type || (type === 'todo' && isTodo(r)) || (type === 'payments' && !isTodo(r))) && q.trim().toLowerCase().split(/\s+/).filter(Boolean).every(w => text(r).includes(w))));
 const inTab = (r: Reminder, t: Tab) => t === 'all' || (t === 'due' ? reminderDue(r) : t === 'upcoming' ? reminderState(r) === 'later' : r.done);
 let shown = $derived(found.filter(r => inTab(r, tab)));
 const count = (t: Tab) => found.filter(r => inTab(r, t)).length;
 const sum = (rs: { amountPaise: number }[]) => rs.reduce((s, r) => s + r.amountPaise, 0);
 let overdue = $derived(store.reminders.filter(r => reminderState(r) === 'overdue'));
 let dueNow = $derived(store.reminders.filter(r => ['today', 'soon'].includes(reminderState(r))));
 let thisMonth = $derived(store.reminders.filter(r => !r.done && !isTodo(r) && r.dueDate.slice(0, 7) <= day.slice(0, 7)));
 let paidMonth = $derived((store.reminders ?? []).filter(r => !isTodo(r)).flatMap(r => r.paid ?? []).filter(p => p.date.slice(0, 7) === day.slice(0, 7)));
 let tiles = $derived([
  ['Overdue', money(sum(overdue)), `${overdue.length} reminder${overdue.length === 1 ? '' : 's'} past their date`],
  ['Due now', money(sum(dueNow)), `${dueNow.length} due today or soon`],
  ['Still to pay this month', money(sum(thisMonth)), `${thisMonth.length} not marked paid`],
  ['Paid this month', money(sum(paidMonth)), `${paidMonth.length} payment${paidMonth.length === 1 ? '' : 's'} marked`],
 ]);
 // Where the payment itself is entered: a salary under Work payments for that employee, anything else under Payments.
 const payHref = (r: Reminder) => r.type === 'salary' && r.partyKind === 'employees' && r.partyId ? `/wages/new?employee=${r.partyId}` : r.partyKind === 'employees' ? '/wages/new' : '/payments/new';
 const sourceName = (r: Reminder) => r.sourceKind === 'orders' ? 'order' : r.sourceKind === 'works' ? 'work' : 'planner';
 // Mark done on something to do, or on a reminder an order or a milestone keeps: no amount, nothing into Expenses.
 async function markDone(r: Reminder) { busy = true; try { toast.success((await store.payReminder(r, { date: today(), amountPaise: 0, note: '', expense: false, method: '' })).message); } catch (err) { toast.error((err as Error).message); } finally { busy = false; } }
 const toggle = (r: Reminder) => opened = opened.includes(r.id) ? opened.filter(x => x !== r.id) : [...opened, r.id];

 // Add or edit. ends: never, on a date (until) or after so many payments (times).
 type Ends = 'never' | 'date' | 'times';
 type Form = { title: string; type: ReminderType; flow: '' | 'receive'; amount?: number; dueDate: string; repeat: ReminderRepeat; every: number; unit: ReminderUnit; ends: Ends; until: string; times?: number; partyKind: '' | 'customers' | 'employees'; partyId: string; notes: string; remindDays: number; mail: boolean; mailTo: string };
 const blank = (): Form => ({ title: '', type: 'task', flow: '', amount: undefined, dueDate: day, repeat: 'once', every: 10, unit: 'day', ends: 'never', until: '', times: undefined, partyKind: '', partyId: '', notes: '', remindDays: 3, mail: false, mailTo: '' });
 // Where its emails go when it names no address of its own.
 let companyMail = $derived(settingsOf(store.company).mailTo.length ? settingsOf(store.company).mailTo.join(', ') : store.company.email || 'no address yet');
 let form = $state<Form>(blank()); let editing = $state<Reminder | null>(null); let formOpen = $state(false); let busy = $state(false); let error = $state('');
 function openForm(r?: Reminder) {
  editing = r ?? null; error = '';
  form = r ? { title: r.title, type: r.type, flow: r.flow ?? '', amount: r.amountPaise ? r.amountPaise / 100 : undefined, dueDate: r.dueDate, repeat: r.repeat, every: r.every || 10, unit: r.unit || 'day', ends: r.times ? 'times' : r.until ? 'date' : 'never', until: r.until ?? '', times: r.times || undefined, partyKind: r.partyKind ?? '', partyId: r.partyId ?? '', notes: r.notes ?? '', remindDays: r.remindDays, mail: r.mail, mailTo: (r.mailTo ?? []).join(', ') } : blank();
  formOpen = true;
 }
 // A type brings whom it is usually for: a salary an employee, a bill a supplier; the person picked goes when that changes.
 // How often it comes follows too: a salary, rent, EMI or utility bill every month, a birthday or renewal every year, any other task once.
 function setType(t: ReminderType) {
  form.type = t; const k = reminderParty[t]; if (k !== form.partyKind) { form.partyKind = k; form.partyId = ''; }
  if (t === 'salary' || t === 'rent' || t === 'loan' || t === 'utility') form.repeat = 'monthly'; else if (t === 'event' || t === 'renewal') form.repeat = 'yearly'; else if (isTaskReminder(t) && !editing) form.repeat = 'once';
  if (isTaskReminder(t)) { form.flow = ''; form.amount = undefined; }
 }
 let formTask = $derived(isTaskReminder(form.type));
 function setFor(k: Form['partyKind']) { if (k !== form.partyKind) { form.partyKind = k; form.partyId = ''; } }
 let partyOptions = $derived(form.partyKind ? store.records.filter(r => r.kind === form.partyKind).map(partyOption) : []);
 // reopen: "Save and open again" on a closed reminder.
 async function save(reopen = false) {
  const amountPaise = Math.round((form.amount || 0) * 100);
  if (amountPaise < 0) { error = 'The amount cannot be below zero.'; return; }
  if (!form.dueDate) { error = 'Choose the date it is due.'; return; }
  const custom = form.repeat === 'custom', repeating = form.repeat !== 'once';
  const every = Math.round(Number(form.every) || 0), times = Math.round(Number(form.times) || 0);
  if (custom && (every < 1 || every > 365)) { error = 'Repeat every 1–365 days, weeks, months or years.'; return; }
  if (repeating && form.ends === 'date' && (!form.until || form.until < form.dueDate)) { error = 'Choose an end date on or after the date it is due.'; return; }
  if (repeating && form.ends === 'times' && (times < 1 || times > 1000)) { error = 'End after 1–1,000 times.'; return; }
  const mailTo = form.mailTo.split(/[\s,;]+/).map(x => x.trim()).filter(Boolean);
  if (mailTo.length > 5) { error = 'A reminder emails up to 5 addresses.'; return; }
  // A blank name is the type and the person: "Salary Ramesh Patel", "Vendor Bill Shreeji Traders".
  if (!form.title.trim() && form.partyId && !listsIn) { busy = true; try { await store.need(['customers', 'employees']); } catch (err) { error = (err as Error).message; return; } finally { busy = false; } }
  const title = form.title.trim() || [reminderTypes[form.type], form.partyId ? nameOf(form.partyId) : ''].filter(Boolean).join(' ');
  const input: ReminderInput = { title, type: form.type, flow: form.flow, amountPaise, dueDate: form.dueDate, repeat: form.repeat, every: custom ? every : 0, unit: custom ? form.unit : undefined, until: repeating && form.ends === 'date' ? form.until : '', times: repeating && form.ends === 'times' ? times : 0, partyKind: form.partyId ? form.partyKind : '', partyId: form.partyId, notes: form.notes, remindDays: Number(form.remindDays) || 0, mail: form.mail, mailTo, ...(reopen ? { done: false } : {}) };
  busy = true; error = '';
  try { toast.success((await store.saveReminder(input, editing?.id)).message); formOpen = false; } catch (err) { error = (err as Error).message; } finally { busy = false; }
 }

 // Mark paid: the date it was paid and how much; a repeating reminder moves to its next date. The payment goes into Expenses (how it was
 // paid, in the metal's book the app is in) unless unticked.
 let paying = $state<Reminder | null>(null); let pay = $state<{ date: string; amount?: number; note: string; expense: boolean; method: string }>({ date: day, note: '', expense: true, method: 'Cash' });
 function openPay(r: Reminder) { paying = r; pay = { date: today(), amount: r.amountPaise ? r.amountPaise / 100 : undefined, note: '', expense: true, method: 'Cash' }; error = ''; }
 async function markPaid(e: SubmitEvent) {
  e.preventDefault(); if (!paying) return;
  const amountPaise = Math.round((pay.amount || 0) * 100);
  if (amountPaise < 0) { error = 'The amount cannot be below zero.'; return; }
  busy = true; error = '';
  try { toast.success((await store.payReminder(paying, { date: pay.date, amountPaise, note: pay.note.trim(), expense: pay.expense, method: pay.method })).message); paying = null; } catch (err) { error = (err as Error).message; } finally { busy = false; }
 }
 async function emailNow(r: Reminder) { busy = true; try { toast.success((await store.emailReminder(r)).message); } catch (err) { toast.error((err as Error).message); } finally { busy = false; } }
 async function undo(r: Reminder) { busy = true; try { toast.success((await store.undoReminder(r)).message); } catch (err) { toast.error((err as Error).message); } finally { busy = false; } }
 let removing = $state<Reminder | null>(null);
 async function remove() { if (!removing) return; const gone = removing; busy = true; removing = null; try { toast.success((await store.deleteReminder(gone)).message); } catch (err) { toast.error((err as Error).message); } finally { busy = false; } }
</script>

<div class="grid gap-4">
 <div class="flex flex-wrap items-start justify-between gap-3">
  <div><h2 class="flex items-center gap-2 text-2xl font-semibold tracking-tight"><BellRing class="size-5"/>Annex Reminder</h2><p class="label">Tasks, calls, meetings, deliveries, renewals and birthdays, and payments: salaries, bills, rent, EMIs and tax, each on its date. Marking a payment paid adds it to Expenses; a repeating reminder moves to its next date.</p></div>
  {#if writable}<Button onclick={() => openForm()}><Plus data-icon="inline-start"/>New reminder</Button>{/if}
 </div>

 <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
  {#each tiles as [label, big, small] (label)}<div class="rounded-lg border bg-white p-3 sm:p-4"><div class="label">{label}</div><div {@attach fit} class="mt-1 text-lg font-semibold tabular-nums sm:text-xl">{big}</div><div class="label">{small}</div></div>{/each}
 </div>

 <div class="flex flex-wrap items-center gap-2">
  <Tabs.Root value={tab} onValueChange={v => { if (v) tab = v as Tab }}>
   <Tabs.List class="no-scrollbar max-w-full justify-start overflow-x-auto" aria-label="Reminders">
    {#each tabs as [value, label] (value)}<Tabs.Trigger {value} class="shrink-0">{label} ({count(value)})</Tabs.Trigger>{/each}
   </Tabs.List>
  </Tabs.Root>
  <div class="relative min-w-48 flex-1"><Search class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" aria-label="Search reminders" placeholder="Search name, person or note" bind:value={q}/></div>
  <NativeSelect class="w-auto" aria-label="Type" bind:value={type}><option value="all">All types</option><optgroup label="To do"><option value="todo">Everything to do</option>{#each [...taskReminderTypes, 'order', 'milestone', 'work'] as const as value (value)}<option {value}>{reminderTypes[value]}</option>{/each}</optgroup><optgroup label="Payments"><option value="payments">All payments</option>{#each ownReminderTypes as value (value)}<option {value}>{reminderTypes[value]}</option>{/each}</optgroup></NativeSelect>
 </div>

 <ul class="divide-y overflow-hidden rounded-lg border bg-white">
  {#each shown as r (r.id)}
   {const st=$derived(reminderState(r))}{const Icon=$derived(icons[r.type]??CalendarClock)}{const open=$derived(opened.includes(r.id))}{const todo=$derived(isTodo(r))}
   <li class="grid gap-2 p-3 sm:p-4">
    <div class="flex flex-wrap items-start gap-3">
     <span class={['grid size-10 shrink-0 place-items-center rounded-lg', st === 'overdue' ? 'bg-red-500/10 text-red-700' : st === 'done' ? 'bg-emerald-500/10 text-emerald-700' : 'bg-muted']}><Icon class="size-5"/></span>
     <div class="min-w-0 flex-1">
      <div class="flex flex-wrap items-center gap-x-2 gap-y-1"><span class="font-semibold">{r.title}</span><span class={['rounded px-1.5 py-0.5 text-xs font-medium', pill[st]]}>{reminderWhen(r)}</span></div>
      <div class="label">{reminderTypes[r.type]} · <span class="inline-flex items-center gap-1"><Repeat class="size-3"/>{reminderRepeatLabel(r)}</span>{#if r.mail} · <span class="inline-flex items-center gap-1" title={`Emails ${r.mailTo?.length ? r.mailTo.join(', ') : companyMail}${r.mailedAt ? `; last on ${dateLabel(r.mailedAt.slice(0, 10))}` : ''}`}><Mail class="size-3"/>Email</span>{/if}{#if r.partyId} · {#if r.partyKind === 'employees'}<a class="hover:underline" href={`/employees/${r.partyId}`}>{nameOf(r.partyId)}</a>{:else}<a class="hover:underline" href={`/customers/${r.partyId}`}>{nameOf(r.partyId)}</a>{/if}{/if}</div>
      {#if r.notes}<p class="label mt-0.5 line-clamp-2">{r.notes}</p>{/if}
     </div>
     <div class="text-right">{#if !todo}<div class={['font-semibold tabular-nums', r.flow === 'receive' && 'text-emerald-700']}>{r.amountPaise ? `${r.flow === 'receive' ? '+' : ''}${money(r.amountPaise)}` : '—'}</div><div class="label text-xs">{r.flow === 'receive' ? 'To receive' : 'To pay'}</div>{/if}<div class="label">{r.done ? 'Closed' : dateLabel(r.dueDate)}</div></div>
    </div>
    <div class="flex flex-wrap items-center gap-1 sm:pl-13">
     {#if todo}
      {#if writable && !r.done}<Button size="sm" variant={st === 'later' ? 'outline' : 'default'} disabled={busy} onclick={() => markDone(r)}><CircleCheck data-icon="inline-start"/>Mark done</Button>{/if}
      {#if r.sourceKind}<Button size="sm" variant="ghost" href={reminderSourceHref(r)}><Link2 data-icon="inline-start"/>Open {sourceName(r)}</Button>{/if}
     {:else}
      {#if writable && !r.done}<Button size="sm" variant={st === 'later' ? 'outline' : 'default'} disabled={busy} onclick={() => openPay(r)}><CircleCheck data-icon="inline-start"/>{r.flow === 'receive' ? 'Mark received' : 'Mark paid'}</Button>{/if}
      {#if !r.done}<Button size="sm" variant="ghost" href={payHref(r)}><ExternalLink data-icon="inline-start"/>{r.partyKind === 'employees' ? 'Work payment' : 'Payment'}</Button>{/if}
     {/if}
     {#if writable && !r.done}<Button size="sm" variant="ghost" disabled={busy} title={`Email it now to ${r.mailTo?.length ? r.mailTo.join(', ') : companyMail}`} onclick={() => emailNow(r)}><Send data-icon="inline-start"/>Email now</Button>{/if}
     {#if r.paid?.length}<Button size="sm" variant="ghost" aria-expanded={open} onclick={() => toggle(r)}>{#if open}<ChevronDown data-icon="inline-start"/>{:else}<ChevronRight data-icon="inline-start"/>{/if}{todo ? 'Done' : 'Paid'} {r.paid.length}×</Button>{/if}
     {#if writable}<span class="ml-auto flex gap-1"><Button size="icon-sm" variant="ghost" aria-label={`Edit ${r.title}`} disabled={busy} onclick={() => openForm(r)}><Pencil/></Button><Button size="icon-sm" variant="ghost" class="text-destructive" aria-label={`Delete ${r.title}`} disabled={busy} onclick={() => removing = r}><Trash2/></Button></span>{/if}
    </div>
    {#if open && r.paid?.length}<div class="grid gap-1 rounded-md bg-muted/50 p-2 sm:ml-13">
     {#each [...r.paid].reverse() as p, i (i)}<div class="flex flex-wrap items-center justify-between gap-x-3 text-sm"><span>Due {dateLabel(p.dueDate)} · {todo ? 'done' : 'paid'} {dateLabel(p.date)}{p.by ? ` by ${p.by}` : ''}{p.note ? ` · ${p.note}` : ''}{#if p.expenseId} · <a class="inline-flex items-center gap-1 hover:underline" href={`/expenses/${p.expenseId}`}><Wallet class="size-3"/>In Expenses</a>{/if}</span>{#if !todo}<span class="tabular-nums">{p.amountPaise ? money(p.amountPaise) : '—'}</span>{/if}</div>{/each}
     {#if writable}<Button size="sm" variant="ghost" class="justify-self-start" disabled={busy} title={r.paid.at(-1)?.expenseId ? 'Its expense is taken off too' : r.sourceKind === 'planners' ? 'The milestone is open again' : ''} onclick={() => undo(r)}><RotateCcw data-icon="inline-start"/>{todo ? 'Open it again' : 'Take back the last payment'}</Button>{/if}
    </div>{/if}
   </li>
  {:else}
   <li class="grid justify-items-center gap-2 px-4 py-10 text-center"><BellRing class="text-muted-foreground size-6"/><p class="label">{store.reminders.length ? (tab === 'due' ? 'Nothing is due. Upcoming ones show under Upcoming.' : 'No reminders here.') : 'No reminders yet. Add a task, call, meeting, renewal, salary, bill or rent to be reminded before its date.'}</p>{#if writable && !store.reminders.length}<Button size="sm" variant="outline" onclick={() => openForm()}><Plus data-icon="inline-start"/>New reminder</Button>{/if}</li>
  {/each}
 </ul>
</div>

<Dialog.Root bind:open={formOpen}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg">
 <Dialog.Header><Dialog.Title>{editing ? `Edit ${editing.title}` : 'New reminder'}</Dialog.Title><Dialog.Description>{formTask ? 'What to do, for whom and when.' : 'What to pay, to whom and when. Its payments stay when you change it.'}</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={e => { e.preventDefault(); void save(); }}>
  {#if editing?.sourceKind}<p class="label rounded-md border p-3">{editing.title} follows its {sourceName(editing)}: change its name, date or person there (<a class="underline" href={reminderSourceHref(editing)}>open it</a>). Here: when it starts reminding, notes and emails.</p>
  {:else}{#each [['To do', taskReminderTypes], ['Payment', ownReminderTypes]] as const as [heading, types] (heading)}<div class="field"><span class="label">{heading}</span><div class="flex flex-wrap gap-1.5" role="group" aria-label={`${heading} reminders`}>{#each types as value (value)}{const Icon=$derived(icons[value])}<Button type="button" size="sm" variant={form.type === value ? 'default' : 'outline'} aria-pressed={form.type === value} onclick={() => setType(value)}><Icon data-icon="inline-start"/>{reminderTypes[value]}</Button>{/each}</div></div>{/each}{/if}
  <div class="grid gap-3 sm:grid-cols-2">
   {#if !editing?.sourceKind}
   <label class="field sm:col-span-2"><span class="label">Name (blank: the type and the person)</span><Input maxlength={100} oninput={titleCase} bind:value={form.title} placeholder={form.type === 'rent' ? 'Shop Rent' : form.type === 'loan' ? 'Car Loan EMI' : form.type === 'tax' ? 'GSTR-3B' : form.type === 'utility' ? 'Electricity Bill' : form.type === 'task' ? 'Clean The Showcase' : form.type === 'renewal' ? 'Hallmark Licence' : form.type === 'event' ? 'Wedding Anniversary' : reminderTypes[form.type]}/></label>
   <div class="field sm:col-span-2"><span class="label">Person</span>
    <ToggleGroup.Root type="single" variant="outline" size="sm" value={form.partyKind} onValueChange={v => setFor((v ?? '') as Form['partyKind'])} aria-label="Person">{#each [['', 'No one'], ['employees', 'Employee'], ['customers', 'Customer or supplier']] as [value, label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
    {#if form.partyKind}{#key form.partyKind}<Combobox label={form.partyKind === 'employees' ? 'Employee' : 'Customer or supplier'} placeholder={form.partyKind === 'employees' ? 'Search an employee' : 'Search a customer or supplier'} options={partyOptions} loading={!listsIn} bind:value={form.partyId}/>{/key}{/if}
   </div>
   {#if !formTask}<div class="field sm:col-span-2"><span class="label">Money</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={form.flow} onValueChange={v => form.flow = (v ?? '') as Form['flow']} aria-label="Pay or receive">{#each [['', 'I pay it'], ['receive', 'I receive it']] as [value, label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
   <label class="field"><span class="label">Amount (₹)</span><Input type="number" min="0" step="0.01" inputmode="decimal" bind:value={form.amount} placeholder="0"/></label>{/if}
   <label class="field"><span class="label">{formTask ? 'On' : 'Due on'}</span><Input type="date" required bind:value={form.dueDate}/></label>
   <label class="field"><span class="label">Repeat</span><NativeSelect class="w-full" bind:value={form.repeat}>{#each Object.entries(reminderRepeats) as [value, label] (value)}<option {value}>{label}</option>{/each}</NativeSelect></label>
   {/if}
   <label class="field"><span class="label">Start reminding</span><NativeSelect class="w-full" bind:value={form.remindDays}>{#each [[0, 'On the day'], [1, '1 day before'], [2, '2 days before'], [3, '3 days before'], [5, '5 days before'], [7, '7 days before'], [10, '10 days before'], [15, '15 days before'], [30, '30 days before'], [45, '45 days before'], [60, '60 days before']] as [value, label] (value)}<option {value}>{label}</option>{/each}</NativeSelect></label>
   {#if !editing?.sourceKind && form.repeat === 'custom'}<div class="field sm:col-span-2"><span class="label">Repeat every</span><div class="grid grid-cols-[6rem_1fr] gap-2"><Input type="number" min="1" max="365" step="1" inputmode="numeric" aria-label="Every how many" bind:value={form.every}/><NativeSelect class="w-full" aria-label="Days, weeks, months or years" bind:value={form.unit}>{#each Object.entries(reminderUnits) as [value, [one, many]] (value)}<option {value}>{Number(form.every) === 1 ? one : many}</option>{/each}</NativeSelect></div></div>{/if}
   {#if !editing?.sourceKind && form.repeat !== 'once'}<div class="field sm:col-span-2"><span class="label">Ends</span>
    <ToggleGroup.Root type="single" variant="outline" size="sm" value={form.ends} onValueChange={v => { if (v) form.ends = v as Ends; }} aria-label="Ends">{#each [['never', 'Never'], ['date', 'On a date'], ['times', 'After a number of times']] as [value, label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
    {#if form.ends === 'date'}<Input type="date" aria-label="Last date" min={form.dueDate} bind:value={form.until}/><span class="label">Marking it {formTask ? 'done' : 'paid'} past this date closes it.</span>
    {:else if form.ends === 'times'}<div class="flex items-center gap-2"><Input class="w-28" type="number" min="1" max="1000" step="1" inputmode="numeric" aria-label="Times" placeholder="12" bind:value={form.times}/><span class="label">times{editing ? `, ${Math.max(editing.count ?? 0, editing.paid?.length ?? 0)} marked ${formTask ? 'done' : 'paid'} so far` : ''}; it closes after the last one{formTask ? '' : ' (an EMI of 24 months: 24)'}.</span></div>{/if}
   </div>{/if}
   <label class="field sm:col-span-2"><span class="label">Notes (optional)</span><Input maxlength={500} bind:value={form.notes} placeholder={formTask ? 'Phone number, address, what to bring…' : 'Account number, bill number…'}/></label>
   <div class="field sm:col-span-2 rounded-md border p-3">
    <label class="flex items-start gap-2"><Checkbox class="mt-0.5" bind:checked={form.mail}/><span><span class="flex items-center gap-1.5 font-medium"><Mail class="size-4"/>Send email reminders</span><span class="label block">On the first reminding day, on the due day and once when it is overdue, from 8 am. Email now works either way.</span></span></label>
    <label class="field mt-2"><span class="label">Email to (optional, up to 5, comma between)</span><Input type="text" inputmode="email" autocomplete="off" maxlength={600} bind:value={form.mailTo} placeholder={companyMail}/><span class="label">Blank: {companyMail} (Settings → Notifications).</span></label>
   </div>
  </div>
  {#if error && formOpen}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
  <Dialog.Footer class="gap-2">
   {#if editing?.done && !editing.sourceKind}<Button type="button" variant="outline" disabled={busy} onclick={() => save(true)}><RotateCcw data-icon="inline-start"/>Save and open again</Button>{/if}
   <Button type="button" variant="ghost" onclick={() => formOpen = false}>Cancel</Button><Button type="submit" disabled={busy}>{busy ? 'Saving…' : 'Save'}</Button>
  </Dialog.Footer>
 </form>
</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!paying} onOpenChange={o => { if (!o) paying = null; }}><Dialog.Content class="sm:max-w-md">
 <Dialog.Header><Dialog.Title>Mark {paying?.title} {paying?.flow === 'receive' ? 'received' : 'paid'}</Dialog.Title><Dialog.Description>{paying?.repeat === 'once' ? 'The reminder closes.' : `It moves to its next date (${paying ? reminderRepeatLabel(paying).toLowerCase() : ''})${paying?.until || paying?.times ? ', or closes after its last one' : ''}.`} {pay.expense ? `The payment goes into Expenses as ${paying ? reminderTypes[paying.type] : ''}.` : 'Nothing goes into Expenses.'}{paying?.partyId ? ` A balance with ${nameOf(paying.partyId)} moves only by a payment entered under ${paying.partyKind === 'employees' ? 'Work payments' : 'Payments'}.` : ''}</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={markPaid}>
  <div class="grid gap-3 sm:grid-cols-2">
   <label class="field"><span class="label">{paying?.flow === 'receive' ? 'Received on' : 'Paid on'}</span><Input type="date" required bind:value={pay.date}/></label>
   <label class="field"><span class="label">Amount (₹)</span><Input type="number" min="0" step="0.01" inputmode="decimal" bind:value={pay.amount} placeholder="0"/></label>
   <label class="field sm:col-span-2"><span class="label">Note (optional)</span><Input maxlength={200} bind:value={pay.note} placeholder="UPI ref, cheque number…"/></label>
   <div class="field sm:col-span-2 rounded-md border p-3">
    <label class="flex items-start gap-2"><Checkbox class="mt-0.5" bind:checked={pay.expense}/><span><span class="flex items-center gap-1.5 font-medium"><Wallet class="size-4"/>Add to Expenses & Incomes</span><span class="label block">As {paying?.flow === 'receive' ? 'an income' : 'an expense'}, {paying ? reminderTypes[paying.type] : ''}, named {paying?.title}, in the {store.metal} book. Taking the payment back takes it off.</span></span></label>
    {#if pay.expense}<label class="field mt-2"><span class="label">{paying?.flow === 'receive' ? 'Received by' : 'Paid by'}</span><NativeSelect class="w-full" bind:value={pay.method}>{#each payMethods as m (m)}<option value={m}>{m}</option>{/each}</NativeSelect></label>{/if}
   </div>
  </div>
  {#if error && paying}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
  <Dialog.Footer class="gap-2">{#if paying}<Button type="button" variant="ghost" href={payHref(paying)}><ExternalLink data-icon="inline-start"/>Enter the payment</Button>{/if}<Button type="submit" disabled={busy}><CircleCheck data-icon="inline-start"/>{busy ? 'Saving…' : paying?.flow === 'receive' ? 'Mark received' : 'Mark paid'}</Button></Dialog.Footer>
 </form>
</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!removing} onOpenChange={o => { if (!o) removing = null; }}><Dialog.Content class="sm:max-w-md">
 <Dialog.Header><Dialog.Title>Delete {removing?.title}?</Dialog.Title><Dialog.Description>{removing?.sourceKind ? `The reminder goes, and its ${sourceName(removing)} stops reminding; tick Remind there to have it again.` : removing && isTodo(removing) ? 'The reminder and its history go.' : 'The reminder and its list of payments go. Payments entered under Payments or Work payments stay.'}</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="ghost" onclick={() => removing = null}>Keep</Button><Button variant="destructive" disabled={busy} onclick={remove}>{busy ? 'Deleting…' : 'Delete'}</Button></div>
</Dialog.Content></Dialog.Root>
