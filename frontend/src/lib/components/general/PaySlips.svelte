<script lang="ts">
 import { untrack } from 'svelte';
 import * as Table from '$lib/components/ui/table';
 import { Printer, Search } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import DatePresets from './DatePresets.svelte';
 import SlipPreview from './SlipPreview.svelte';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { getLabelSize, labelPresets, marginFor, setLabelSize } from '$lib/labels';
 import { printSlips, saveSlipChoice, slipChoice, slipCounts, slipFields, slipPresets, slipPrinters, type Slip, type SlipChoice, type SlipField, type SlipFit, type SlipPrinter, type SlipRoll } from '$lib/slips';
 import { buildEmployeeStatement, lastWage } from '$lib/statement';
 import { canRead, dateLabel, money, printOf, today, type ERPRecord, type Kind } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Work pay slips, many employees at once: each one's works in the period, what was paid in it and what is to pay now, printed together
 // on a normal, thermal or label printer (see slips.ts). The period is each employee's own since their last work payment, or dates.
 // employees: those ticked when it opens (an employee's page opens it for them); otherwise everyone with work in the period.
 let { open = $bindable(false), store, employees: start = [] }: { open?: boolean; store: WorkspaceStore; employees?: string[] } = $props();
 // What is to pay counts every work and every payment, so the three lists load whole first, whichever page this opened on (v2.13: from
 // the Works list the payments were missing, and too much showed as to pay). Until they are in, nothing shows and nothing prints.
 const payLists: Kind[] = ['employees', 'works', 'wages'];
 const allowed = $derived(payLists.every(k => canRead(store.user?.role ?? '', k)));
 const ready = $derived(allowed && store.has(payLists));
 let loadError = $state('');
 $effect(() => { if (allowed) untrack(() => { loadError = ''; store.need(payLists).catch(e => { loadError = (e as Error).message; }); }); });
 const saved = slipChoice();
 let printer = $state<SlipPrinter>(saved.printer); let roll = $state<SlipRoll>(saved.roll); let each = $state(saved.each); let count = $state(saved.count);
 // What the slips show: kept per browser with the printer, as soon as a box is touched.
 let fields = $state<SlipField[]>([...saved.fields]);
 let choice = $derived<SlipChoice>({ printer, roll, each, fields, count });
 const keep = () => saveSlipChoice(choice);
 const show = (f: SlipField, on: boolean) => { fields = on ? [...new Set([...fields, f])] : fields.filter(x => x !== f); keep(); };
 const same = (list: SlipField[]) => fields.length === list.length && list.every(f => fields.includes(f));
 // How the slips came out on the paper, as the preview laid them out. It takes the first ones alone: nobody looks through hundreds.
 const most = 60;
 let fit = $state<SlipFit | null>(null);
 let label = $state(getLabelSize('slip'));
 let period = $state<'last' | 'dates'>('last'); let from = $state(''); let to = $state(today());
 let query = $state('');
 const initial = () => start.length ? [...start] : null;
 // null until a box is touched: then the default (work in the period) stops following the period.
 let ticked = $state<string[] | null>(initial());
 let employees = $derived((ready ? store.records : []).filter(r => r.kind === 'employees').sort((a, b) => a.name.localeCompare(b.name)));
 // Each employee's works and work payments in one pass, in the list's order (newest first), which the statement turns round.
 let own = $derived.by(() => {
  const m = new Map<string, ERPRecord[]>();
  if (ready) for (const r of store.records) if ((r.kind === 'works' || r.kind === 'wages') && r.customerId) { const list = m.get(r.customerId); if (list) list.push(r); else m.set(r.customerId, [r]); }
  return m;
 });
 let built = $derived.by((): { rows: Slip[]; error: string } => {
  try {
   return { error: '', rows: employees.map(e => {
    const mine = own.get(e.id) ?? [];
    const last = period === 'last' ? lastWage(e.id, mine) : undefined;
    const statement = buildEmployeeStatement(e, mine, store.company, period === 'last' ? { after: last?.id } : { from, to });
    const span = period === 'last' ? (last ? `Since the payment of ${dateLabel(last.date)} (${last.code})` : 'Since the last settlement') : `${from ? dateLabel(from) : 'Since the last settlement'} to ${dateLabel(to || today())}`;
    return { employee: e, statement, period: span };
   }) };
  } catch (e) { return { rows: [], error: (e as Error).message }; }
 });
 let rows = $derived(built.rows);
 let picked = $derived(ticked ?? rows.filter(r => r.statement.works > 0).map(r => r.employee.id));
 let shown = $derived(rows.filter(r => !query.trim() || `${r.employee.name} ${r.employee.code} ${r.employee.phones.join(' ')}`.toLowerCase().includes(query.trim().toLowerCase())));
 let chosen = $derived(rows.filter(r => picked.includes(r.employee.id)));
 let toPay = $derived(chosen.reduce((t, r) => t + Math.max(0, -r.statement.closingPaise), 0));
 const tick = (id: string, on: boolean) => { ticked = on ? [...new Set([...picked, id])] : picked.filter(x => x !== id); };
 const tickAll = (on: boolean) => { const ids = shown.map(r => r.employee.id); ticked = on ? [...new Set([...picked, ...ids])] : picked.filter(id => !ids.includes(id)); };
 function pickLabel(name: string) { const p = labelPresets.find(x => x.name === name); if (p) { label = { w: p.w, h: p.h, m: marginFor(p.w, p.h) }; setLabelSize('slip', label); } }
 function run() {
  keep();
  try { printSlips(store.company, chosen, choice, label); } catch (e) { toast.error((e as Error).message); }
 }
 const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? '' : 's'}`;
</script>

<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl xl:max-w-6xl">
 <Dialog.Header><Dialog.Title>Pay slips</Dialog.Title><Dialog.Description>A slip an employee: their works in the period, what was paid in it and what is to pay now. Tick the employees and print them together.</Dialog.Description></Dialog.Header>
 <div class="grid items-start gap-5 xl:grid-cols-[minmax(0,1fr)_minmax(0,25rem)]">
 <div class="grid min-w-0 gap-4">
  <div class="grid gap-2 sm:grid-cols-3" role="radiogroup" aria-label="Printer">
   {#each slipPrinters as p (p.id)}<button type="button" role="radio" aria-checked={printer === p.id} class={['grid gap-0.5 rounded-lg border p-3 text-left', printer === p.id ? 'border-black ring-1 ring-black' : 'hover:bg-muted']} onclick={() => { printer = p.id; keep(); }}><span class="font-medium">{p.label}</span><span class="label">{p.note}</span></button>{/each}
  </div>
  {#if printer === 'thermal'}<label class="grid gap-1.5 sm:max-w-xs"><span class="text-sm font-medium">Roll width</span><NativeSelect class="w-full" bind:value={roll} onchange={keep}><option value={80}>80 mm (3 inch)</option><option value={58}>58 mm (2 inch)</option></NativeSelect></label>
  {:else if printer === 'label'}<label class="grid gap-1.5 sm:max-w-sm"><span class="text-sm font-medium">Label size</span><NativeSelect class="w-full" value={labelPresets.find(p => p.w === label.w && p.h === label.h)?.name ?? 'custom'} onchange={e => pickLabel(e.currentTarget.value)}>{#each labelPresets as p (p.name)}<option value={p.name}>{p.name}</option>{/each}<option value="custom" disabled>Custom: {label.w} × {label.h} mm</option></NativeSelect><span class="label">Kept for this browser; Settings → Labels sets a custom size and the margin.</span></label>
  {:else}<label class="grid gap-1.5 sm:max-w-sm"><span class="text-sm font-medium">Slips on a page</span><NativeSelect class="w-full" bind:value={count} onchange={keep}>{#each slipCounts as n (n)}<option value={n}>{n ? n : 'As many as fit'}</option>{/each}</NativeSelect><span class="label">{count ? 'The page in equal parts; the type gets smaller where a slip is long.' : 'The less a slip shows, the more of them fit.'} Prints on the page size of Settings → Printing ({printOf(store.company).pageSize}).</span></label>{/if}
  <div class="grid gap-3 sm:grid-cols-[minmax(0,1fr)_auto_auto] sm:items-end">
   <label class="grid gap-1.5"><span class="text-sm font-medium">Period</span><NativeSelect class="w-full" bind:value={period}><option value="last">Since each one’s last work payment</option><option value="dates">Between dates</option></NativeSelect></label>
   {#if period === 'dates'}<label class="grid gap-1.5"><span class="text-sm font-medium">From</span><Input type="date" bind:value={from} max={to || undefined}/></label><label class="grid gap-1.5"><span class="text-sm font-medium">To</span><Input type="date" bind:value={to} min={from || undefined}/></label>{/if}
  </div>
  {#if period === 'dates'}<DatePresets bind:from bind:to/>{/if}
  <section class="@container grid gap-3 rounded-lg border p-4" aria-label="What the slip shows">
   <div class="grid gap-2"><h3 class="font-medium">What the slip shows</h3><div class="flex flex-wrap gap-1.5">{#each slipPresets as p (p.label)}<Button variant={same(p.fields) ? 'default' : 'outline'} size="sm" aria-pressed={same(p.fields)} onclick={() => { fields = [...p.fields]; keep(); }}>{p.label}</Button>{/each}</div></div>
   <fieldset class="grid gap-2.5 border-t pt-3"><legend class="sr-only">Works</legend>
    <div class="flex flex-wrap items-center gap-x-5 gap-y-2"><label class="flex items-center gap-2 text-sm font-medium"><Checkbox checked={fields.includes('works')} onCheckedChange={v => show('works', v)}/>Works table</label>
     <label class="flex items-center gap-2 text-sm"><Checkbox bind:checked={() => each, v => { each = v; keep(); }} disabled={!fields.includes('works')}/>List each work <span class="label">(off: each template’s works added up, shorter)</span></label></div>
    <div class="grid grid-cols-2 gap-x-4 gap-y-2 @md:grid-cols-3 @xl:grid-cols-4">{#each slipFields[1].fields as [f, name] (f)}<label class="flex items-center gap-2 text-sm"><Checkbox checked={fields.includes(f)} disabled={!fields.includes('works')} onCheckedChange={v => show(f, v)}/>{name}</label>{/each}</div>
   </fieldset>
   <div class="grid grid-cols-1 gap-x-4 gap-y-3 border-t pt-3 @xs:grid-cols-2 @md:grid-cols-3">
    {#each slipFields.filter((_, i) => i !== 1) as g (g.group)}<fieldset class="grid content-start gap-2"><legend class="label mb-1.5 font-medium">{g.group}</legend>
     {#each g.fields as [f, name] (f)}<label class="flex items-center gap-2 text-sm"><Checkbox checked={fields.includes(f)} onCheckedChange={v => show(f, v)}/>{name}</label>{/each}
    </fieldset>{/each}
   </div>
  </section>
  <div class="relative"><Search class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" type="search" aria-label="Search employees" placeholder="Search employees…" bind:value={query}/></div>
  {#if built.error}<p class="text-destructive" role="alert">{built.error}</p>{/if}
  <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr>
   <th class="w-8"><Checkbox aria-label="Tick every employee listed" disabled={!shown.length} checked={shown.length > 0 && shown.every(r => picked.includes(r.employee.id))} onCheckedChange={v => tickAll(v)}/></th>
   <th>Employee</th><th class="num">Works</th><th class="num">Work</th><th class="num">Paid</th><th class="num">To pay</th>
  </tr></thead><tbody>
   {#each shown as r (r.employee.id)}{const s = $derived(r.statement)}<tr class={[picked.includes(r.employee.id) && 'bg-muted/50']}>
    <td><Checkbox aria-label={`Tick ${r.employee.name}`} checked={picked.includes(r.employee.id)} onCheckedChange={v => tick(r.employee.id, v)}/></td>
    <td><span class="font-medium">{r.employee.name}</span><div class="label">{r.period}</div></td>
    <td class="num">{s.works}{#if s.open}<div class="label">{s.open} unfinished</div>{/if}</td>
    <td class="num">{money(s.workPaise)}</td><td class="num">{s.paidPaise ? money(s.paidPaise) : '—'}</td>
    <td class="num font-semibold whitespace-nowrap">{s.closingPaise < 0 ? money(-s.closingPaise) : s.closingPaise > 0 ? `${money(s.closingPaise)} advance` : '—'}</td>
   </tr>{:else}<tr><td colspan="6" class="label py-6 text-center">{!allowed ? 'Your role does not open employees, works and work payments, which a balance needs.' : loadError || (!ready ? 'Loading works and payments…' : employees.length ? 'No employee matches.' : 'No employees yet.')}</td></tr>{/each}
  </tbody></Table.Root></div>
 </div>
 <section class="grid min-w-0 gap-2" aria-label="Preview">
  <div class="flex flex-wrap items-baseline justify-between gap-2"><h3 class="font-medium">Preview</h3>{#if chosen.length && fit}<span class="label">{printer === 'normal' ? `${plural(fit.most, 'slip')} on a page · ${chosen.length > most ? 'about ' : ''}${plural(chosen.length > most ? Math.ceil(fit.pages * chosen.length / most) : fit.pages, 'page')}` : plural(chosen.length > most ? chosen.length : fit.pages, printer === 'label' ? 'label' : 'slip')}</span>{/if}</div>
  {#if chosen.length}<SlipPreview company={store.company} slips={chosen.slice(0, most)} {choice} {label} onfit={f => fit = f}/>
   {#if fit?.long && printer !== 'thermal'}<p class="label">{plural(fit.long, 'slip')} too long for one place: the rest goes on in the next, marked 1 of 2, 2 of 2.</p>{/if}
   {#if chosen.length > most}<p class="label">The first {most} slips; all {chosen.length} print.</p>{/if}
  {:else}<p class="label rounded-lg border border-dashed p-6 text-center">Tick an employee to see the slip here.</p>{/if}
 </section>
 </div>
 <div class="flex flex-wrap items-center justify-between gap-2">
   <span class="label">{plural(chosen.length, 'slip')} · {money(toPay)} to pay</span>
   <div class="flex gap-2"><Button variant="ghost" onclick={() => open = false}>Close</Button><Button disabled={!chosen.length} onclick={run}><Printer data-icon="inline-start"/>Print {plural(chosen.length, 'slip')}</Button></div>
 </div>
</Dialog.Content></Dialog.Root>
