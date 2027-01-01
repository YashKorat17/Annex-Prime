<script lang="ts">
 import { fit } from '$lib/fit';
 import * as Table from '$lib/components/ui/table';
 import { onDestroy } from 'svelte';
 import { Plus, Trash2, Copy, Star, Check, Columns3, Wand2, Hammer } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { Textarea } from '$lib/components/ui/textarea';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { blankEmployeeCost, copyEmployeeCost, costPerMonth, costPers, employeeActuals, employeeCostTotals, employeeTemplates, grams, money, percent, outputUnits, rateRupees, rateSplit, settingsOf, uid, type CostPer, type EmployeeCost, type ERPRecord, type OutputUnit, type WorkTemplate } from '$lib/types';
 // The employee cost estimator, the product marginer's twin for the people who make the products: what one employee costs the company in
 // a month (salary, food, room, a yearly bonus, a daily allowance…) and the work they give in a day, so each gram, piece or hour of their
 // work has a cost and, at the rate the company charges for it, a profit. Versions as on the marginer (one primary), auto-save, and beside
 // it what their work entries really did lately, which can fill the estimate's quantities.
 let { employee, store, writable }: { employee: ERPRecord; store: WorkspaceStore; writable: boolean } = $props();
 // The editor keeps rupees, units, percents and hours as typed; saving turns them into paise, thousandths, hundredths of a percent and minutes.
 type EditCost = { id: string; name: string; amount?: number; per: CostPer };
 type EditOut = { id: string; name: string; templateId: string; unit: OutputUnit; qty?: number; share?: number; pay?: number; charge?: number };
 type Edit = { id: string; name: string; primary: boolean; notes: string; updatedAt: string; days?: number; hours?: number; costs: EditCost[]; outputs: EditOut[] };
 const n = (v: number | undefined, by: number) => Math.round((Number(v) || 0) * by);
 const toEdit = (e: EmployeeCost): Edit => ({ id: e.id, name: e.name, primary: e.primary, notes: e.notes ?? '', updatedAt: e.updatedAt, days: e.daysPerMonth, hours: e.minutesPerDay / 60,
  costs: (e.costs ?? []).map(l => ({ id: l.id, name: l.name, amount: l.amountPaise ? l.amountPaise / 100 : undefined, per: l.per })),
  outputs: (e.outputs ?? []).map(o => ({ id: o.id, name: o.name, templateId: o.templateId ?? '', unit: o.unit, qty: o.qty ? o.qty / 1000 : undefined, share: o.shareBps ? o.shareBps / 100 : undefined, pay: rateRupees(o.payPaise, o.payMilli) || undefined, charge: rateRupees(o.chargePaise, o.chargeMilli) || undefined })) });
 const toApi = (e: Edit): EmployeeCost => ({ id: e.id, name: e.name.trim(), primary: e.primary, notes: e.notes, updatedAt: e.updatedAt, daysPerMonth: n(e.days, 1), minutesPerDay: n(e.hours, 60),
  costs: e.costs.map(l => ({ id: l.id, name: l.name.trim(), amountPaise: n(l.amount, 100), per: l.per })),
  outputs: e.outputs.map(o => { const pay = rateSplit(o.pay), charge = rateSplit(o.charge); return { id: o.id, name: o.name.trim(), templateId: o.templateId, unit: o.unit, qty: n(o.qty, 1000), shareBps: n(o.share, 100), payPaise: pay.paise, payMilli: pay.milli, chargePaise: charge.paise, chargeMilli: charge.milli }; }) });
 const savedList = () => (employee.employeeCosts ?? []).map(toEdit);
 let versions = $state<Edit[]>(savedList());
 let active = $state(versions.find(x => x.primary)?.id ?? versions[0]?.id ?? '');
 let v = $derived(versions.find(x => x.id === active));
 let apiList = $derived(versions.map(toApi));
 let current = $derived(v ? toApi(v) : null);
 let totals = $derived(current ? employeeCostTotals(current) : null);
 const shape = (list: EmployeeCost[]) => JSON.stringify(list.map(m => ({ ...m, updatedAt: '' })));
 let dirty = $derived(shape(apiList) !== shape(savedList().map(toApi)));
 // failed: the estimates as they were when a save failed; auto-save waits for the next change instead of trying them again and again.
 let failed = $state(''); let busy = $state(false); let error = $state(''); let comparing = $state(false); let savedAt = $state('');
 let settings = $derived(settingsOf(store.company));
 const nextName = () => { let i = versions.length + 1; while (versions.some(x => x.name === `Version ${i}`)) i++; return `Version ${i}`; };
 function add(e: EmployeeCost) { const x = toEdit(e); x.primary = !versions.length; versions.push(x); active = x.id; comparing = false; }
 function duplicate() { if (v) add(copyEmployeeCost(toApi(v), `${v.name} copy`)); }
 function remove() { const i = versions.findIndex(x => x.id === active); if (i < 0) return; const was = versions[i].primary; versions.splice(i, 1); if (was && versions[0]) versions[0].primary = true; active = versions[0]?.id ?? ''; }
 function makePrimary() { for (const x of versions) x.primary = x.id === active; }

 // Costs most employees have, to add in one tap.
 const usualCosts: [string, CostPer][] = [['Salary', 'month'], ['Food', 'month'], ['Room rent', 'month'], ['Travel', 'month'], ['PF and ESI', 'month'], ['Tools and consumables', 'month'], ['Bonus', 'year'], ['Daily allowance', 'day']];
 const addCost = (name = '', per: CostPer = 'month') => v?.costs.push({ id: uid(), name, per });

 // The employee's work templates (theirs, else all) and what they bring: a gram or a piece as the unit, the rate their latest work on it
 // paid as the pay, and the customer rate of the process type on that template as the charge.
 let templates = $derived(employeeTemplates(store.company, employee));
 const unitOf = (t?: WorkTemplate): OutputUnit => t?.type === 'piece' ? 'pieces' : 'grams';
 let works = $derived(store.records.filter(r => r.kind === 'works' && r.customerId === employee.id).sort((a, b) => b.date.localeCompare(a.date)));
 function payOf(t: WorkTemplate) { const w = works.find(x => x.templateId === t.id); if (!w) return undefined; const p = t.type === 'piece' ? w.pieceRows?.[0] : w; return p && rateRupees(p.ratePaise, p.rateMilli) || undefined; }
 function chargeOf(t: WorkTemplate) { const p = store.company.processTypes?.find(x => x.templateId === t.id); return p && (t.type === 'piece' && rateRupees(p.pieceRatePaise, p.pieceRateMilli) || rateRupees(p.ratePaise, p.rateMilli)) || undefined; }
 function addOutput(t?: WorkTemplate) { if (!v) return; v.outputs.push({ id: uid(), name: t?.name ?? '', templateId: t?.id ?? '', unit: unitOf(t), pay: t ? payOf(t) : undefined, charge: t ? chargeOf(t) : undefined }); }
 let missing = $derived(templates.filter(t => !v?.outputs.some(o => o.templateId === t.id)));
 function pickTemplate(o: EditOut, id: string) { const t = templates.find(x => x.id === id) ?? store.company.workTemplates?.find(x => x.id === id); o.templateId = id; if (!t) return; if (!o.name.trim()) o.name = t.name; o.unit = unitOf(t); o.pay ??= payOf(t); o.charge ??= chargeOf(t); }

 // What their work entries did lately, by template: beside each work, and it can fill the quantities a day.
 let span = $state(30);
 let actual = $derived(employeeActuals(employee, store.records, store.company, span));
 const actualRow = (templateId: string) => templateId ? actual.rows.find(r => r.templateId === templateId) : undefined;
 // A template's output per day worked (on any work), in the unit's thousandths.
 function perDay(templateId: string, unit: OutputUnit) { const r = actualRow(templateId); if (!r || !actual.days || unit === 'hours') return undefined; const q = unit === 'grams' ? r.mg : r.pieces * 1000; return q ? Math.round(q / actual.days) / 1000 : undefined; }
 // Sets each work's quantity a day so that, at its share of the time, it gives what the entries gave per day worked.
 function useActual() {
  if (!v || !totals) return; let set = 0;
  v.outputs.forEach((o, i) => { const d = perDay(o.templateId, o.unit), share = totals!.outputs[i]?.share; if (d && share) { o.qty = Math.round(d / share * 1000) / 1000; set++; } });
  toast[set ? 'success' : 'info'](set ? `Quantities of ${set} work${set === 1 ? '' : 's'} set from the last ${span} days` : `No work entries in the last ${span} days match these works`);
 }

 function check() {
  if (versions.some(x => !x.name.trim())) return 'Give every version a name.';
  if (versions.some(x => !(Number(x.days) >= 1 && Number(x.days) <= 31) || !(Number(x.hours) >= 0.5 && Number(x.hours) <= 24))) return 'Working days are 1–31 a month and working hours ½–24 a day.';
  if (apiList.some(e => e.costs.some(l => l.amountPaise < 0 || !Number.isSafeInteger(l.amountPaise)) || e.outputs.some(o => [o.qty, o.shareBps, o.payPaise, o.chargePaise].some(x => x < 0 || !Number.isSafeInteger(x))))) return 'Costs, quantities, shares, pay and charges cannot be negative.';
  const over = apiList.find(e => e.outputs.reduce((s, o) => s + o.shareBps, 0) > 10000);
  if (over) return `The works of ${over.name} take more than 100% of the working time.`;
  return '';
 }
 async function save(quiet = false) {
  error = check(); if (error || !dirty) return;
  busy = true;
  try { const reply = await store.saveEmployeeCosts(employee, apiList); savedAt = new Intl.DateTimeFormat('en-IN', { hour: '2-digit', minute: '2-digit' }).format(new Date()); if (!quiet) toast.success(reply.message); }
  catch (e) { error = (e as Error).message; failed = shape(apiList); } finally { busy = false; }
 }
 // Auto-save as on the marginer (the same switch): 1.5 seconds after typing stops, one save at a time.
 const autoKey = 'annexprime-marginer-autosave';
 let auto = $state((() => { try { return localStorage.getItem(autoKey) !== 'off'; } catch { return true; } })());
 $effect(() => { try { localStorage.setItem(autoKey, auto ? 'on' : 'off'); } catch { /* no storage */ } });
 let timer: ReturnType<typeof setTimeout> | undefined;
 $effect(() => {
  const due = shape(apiList) !== failed && auto && writable && dirty && !busy && !check(); void apiList;
  clearTimeout(timer);
  if (due) timer = setTimeout(() => void save(true), 1500);
 });
 onDestroy(() => { clearTimeout(timer); if (auto && writable && dirty && !busy && !check()) void store.saveEmployeeCosts(employee, apiList).catch(() => toast.error('The last cost estimate changes could not be saved')); });

 const qtyText = (thousandths: number, unit: OutputUnit) => unit === 'grams' ? grams(thousandths) : `${(thousandths / 1000).toLocaleString('en-IN', { maximumFractionDigits: 2 })} ${outputUnits[unit]}`;
 type Totals = ReturnType<typeof employeeCostTotals>;
 const rows: [string, (t: Totals) => string, string][] = [
  ['Fixed costs a month', t => money(t.fixedPaise), ''], ['Piece pay a month', t => money(t.payPaise), ''], ['Costs a month', t => money(t.monthPaise), 'font-semibold text-rose-700'],
  ['A working day', t => money(t.dayPaise), ''], ['An hour', t => money(t.hourPaise), ''], ['Charged a month', t => t.chargePaise ? money(t.chargePaise) : '—', 'text-blue-700'],
  ['Profit a month', t => t.chargePaise ? `${money(t.profitPaise)} · ${percent(t.marginBps)}` : '—', 'text-emerald-700'],
 ];
</script>

{#snippet figure(label: string, value: string, tone: string, hint: string)}
 <div class="rounded-lg border bg-white px-3 py-2.5"><div class="label">{label}</div><div {@attach fit} class={['text-lg font-semibold tabular-nums', tone]}>{value}</div><div class="label truncate">{hint}</div></div>
{/snippet}

<div class="grid min-w-0 gap-4">
 <div class="flex flex-wrap items-center gap-2" role="tablist" aria-label="Versions">
  {#each versions as x (x.id)}{const t = $derived(employeeCostTotals(toApi(x)))}<Button type="button" role="tab" aria-selected={x.id === active} variant={x.id === active && !comparing ? 'default' : 'outline'} size="sm" class="h-auto py-1.5" title="Costs a month" onclick={() => { active = x.id; comparing = false; }}>{#if x.primary}<Star class="size-3.5" aria-label="Primary"/>{/if}{x.name || 'Unnamed'}<span class="font-normal opacity-75">{money(t.monthPaise)}</span></Button>{/each}
  {#if versions.length > 1}<Button type="button" size="sm" variant={comparing ? 'default' : 'ghost'} onclick={() => comparing = !comparing}><Columns3 data-icon="inline-start"/>Compare</Button>{/if}
  {#if writable}<Button type="button" size="sm" variant="ghost" onclick={() => add(blankEmployeeCost(nextName(), settings))}><Plus data-icon="inline-start"/>New version</Button>{/if}
 </div>

 {#if comparing}
  <div class="overflow-x-auto rounded-lg border bg-white px-2"><Table.Root class="data-table w-full"><thead><tr><th></th>{#each versions as x (x.id)}<th class="num">{x.primary ? '★ ' : ''}{x.name}</th>{/each}</tr></thead><tbody>
   {#each rows as [label, show, tone] (label)}<tr><td class={tone}>{label}</td>{#each apiList as e (e.id)}<td class={['num', tone]}>{show(employeeCostTotals(e))}</td>{/each}</tr>{/each}
   <tr><td>Working days · hours</td>{#each apiList as e (e.id)}<td class="num">{e.daysPerMonth} · {(e.minutesPerDay / 60).toLocaleString('en-IN', { maximumFractionDigits: 2 })} h</td>{/each}</tr>
  </tbody></Table.Root></div>
 {:else if v && current && totals}
  <div class="flex flex-wrap items-end gap-2">
   {#if writable}<label class="field min-w-56 flex-1"><span class="label">Version name</span><Input maxlength={80} bind:value={v.name}/></label>
   {:else}<h3 class="flex-1 text-base font-semibold">{v.name}</h3>{/if}
   {#if v.primary}<span class="flex h-9 items-center gap-1.5 rounded-md bg-amber-50 px-2.5 text-xs font-medium text-amber-800"><Star class="size-3.5"/>Primary: the employee's answer</span>
   {:else if writable}<Button type="button" variant="outline" onclick={makePrimary}><Star data-icon="inline-start"/>Make primary</Button>{/if}
   {#if writable}<Button type="button" variant="outline" onclick={duplicate}><Copy data-icon="inline-start"/>Duplicate</Button>
    <Button type="button" variant="ghost" class="text-destructive" onclick={remove}><Trash2 data-icon="inline-start"/>Delete version</Button>{/if}
  </div>

  <!-- The answer at a glance. -->
  <div class="grid grid-cols-2 gap-2 lg:grid-cols-4">
   {@render figure('Costs a month', money(totals.monthPaise), 'text-rose-700', `${money(totals.yearPaise)} a year`)}
   {@render figure('A working day', money(totals.dayPaise), 'text-rose-700', `${money(totals.hourPaise)} an hour · ${totals.days} days`)}
   {#if current.outputs[0] && totals.outputs[0].unitCost}{@render figure(`Cost of ${current.outputs[0].name || 'the first work'}`, `${money(totals.outputs[0].unitCost)} / ${outputUnits[current.outputs[0].unit]}`, 'text-amber-800', `${qtyText(totals.outputs[0].monthQty, current.outputs[0].unit)} a month`)}
   {:else}{@render figure('Cost per work', '—', '', 'Add the work they give')}{/if}
   {@render figure('Profit a month', totals.chargePaise ? money(totals.profitPaise) : '—', totals.profitPaise < 0 ? 'text-destructive' : 'text-emerald-700', totals.chargePaise ? `Charged ${money(totals.chargePaise)} · ${percent(totals.marginBps)}` : 'Give a work its charge')}
  </div>

  <fieldset class="form-card min-w-0" disabled={!writable}>
   <div class="form-card-head"><h3>Working time</h3><p>The days they work in a month and the hours in a day. A day's cost is the month's divided by the days, and an hour's the day's by the hours.</p></div>
   <div class="grid gap-3 sm:grid-cols-3">
    <label class="field"><span class="label">Working days a month</span><Input type="number" min="1" max="31" step="1" bind:value={v.days}/></label>
    <label class="field"><span class="label">Working hours a day</span><Input type="number" min="0.5" max="24" step="0.25" bind:value={v.hours}/></label>
    <div class="field"><span class="label">A working month</span><span class="py-2 tabular-nums">{Math.round(totals.days * totals.hours)} hours</span></div>
   </div>
  </fieldset>

  <fieldset class="form-card min-w-0" disabled={!writable}>
   <div class="form-card-head"><h3>What {employee.name} costs</h3><p>Pay and everything else the business spends on them: an amount a month, a year (a twelfth goes in each month) or a working day (times the working days).</p></div>
   {#if v.costs.length}<div class="overflow-x-auto"><Table.Root class="data-table w-full min-w-[34rem]"><thead><tr><th>Cost</th><th class="num">Amount (₹)</th><th>Every</th><th class="num">A month</th>{#if writable}<th></th>{/if}</tr></thead><tbody>
    {#each v.costs as l, i (l.id)}<tr>
     <td><Input aria-label="Cost name" maxlength={80} bind:value={l.name} placeholder="e.g. Salary" list="employee-costs"/></td>
     <td class="w-36"><Input aria-label="Amount" type="number" min="0" step="0.01" bind:value={l.amount}/></td>
     <td class="w-40"><NativeSelect class="w-full" aria-label="Every" bind:value={l.per}>{#each Object.entries(costPers) as [p, label] (p)}<option value={p}>{label}</option>{/each}</NativeSelect></td>
     <td class="num whitespace-nowrap font-medium">{money(costPerMonth({ amountPaise: n(l.amount, 100), per: l.per }, totals.days))}</td>
     {#if writable}<td><Button type="button" size="icon" variant="ghost" aria-label="Remove cost" onclick={() => v!.costs.splice(i, 1)}><Trash2/></Button></td>{/if}
    </tr>{/each}
    <tr class="font-semibold"><td colspan="3">Fixed costs a month</td><td class="num text-rose-700">{money(totals.fixedPaise)}</td>{#if writable}<td></td>{/if}</tr>
   </tbody></Table.Root></div>{:else}<p class="label">No costs yet.</p>{/if}
   <datalist id="employee-costs">{#each usualCosts as [name] (name)}<option value={name}></option>{/each}</datalist>
   {#if writable}<div class="flex flex-wrap gap-2"><Button type="button" size="sm" variant="outline" onclick={() => addCost()}><Plus data-icon="inline-start"/>Cost</Button>
    {#each usualCosts.filter(([name]) => !v!.costs.some(l => l.name.toLowerCase() === name.toLowerCase())) as [name, per] (name)}<Button type="button" size="sm" variant="ghost" onclick={() => addCost(name, per)}><Plus data-icon="inline-start"/>{name}</Button>{/each}</div>{/if}
  </fieldset>

  <fieldset class="form-card min-w-0" disabled={!writable}>
   <div class="form-card-head"><h3>The work {employee.name} gives</h3><p>Each work: how much of it they do in a day spent on it alone, the share of their time it takes (blank everywhere: shared evenly), what they are paid for each unit besides their fixed costs (piece work), and what a customer is charged for each. A work's cost is its share of the fixed costs plus its pay.</p></div>
   {#if v.outputs.length}<div class="overflow-x-auto"><Table.Root class="data-table w-full min-w-[62rem]"><thead><tr><th>Work</th><th>Template</th><th>Unit</th><th class="num">A day, alone</th><th class="num">Share of time (%)</th><th class="num">Pay / unit (₹)</th><th class="num">Charge / unit (₹)</th><th class="num">A month</th><th class="num">Cost / unit</th><th class="num">Profit a month</th>{#if writable}<th></th>{/if}</tr></thead><tbody>
    {#each v.outputs as o, i (o.id)}{const t = $derived(totals.outputs[i])}{const real = $derived(perDay(o.templateId, o.unit))}<tr>
     <td><Input aria-label="Work name" maxlength={80} bind:value={o.name} placeholder="e.g. Polish"/></td>
     <td class="w-40"><NativeSelect class="w-full" aria-label="Work template" value={o.templateId} onchange={e => pickTemplate(o, e.currentTarget.value)}><option value="">None</option>{#each store.company.workTemplates ?? [] as tp (tp.id)}<option value={tp.id}>{tp.name}</option>{/each}</NativeSelect></td>
     <td class="w-28"><NativeSelect class="w-full" aria-label="Unit" bind:value={o.unit}>{#each Object.entries(outputUnits) as [u, label] (u)}<option value={u}>{label}</option>{/each}</NativeSelect></td>
     <td class="w-28"><Input aria-label="A day, alone" type="number" min="0" step="0.001" bind:value={o.qty}/></td>
     <td class="w-24"><Input aria-label="Share of time" type="number" min="0" max="100" step="1" bind:value={o.share} placeholder={totals.evenShare ? String(Math.round(t.share * 100)) : '0'}/></td>
     <td class="w-28"><Input aria-label="Pay per unit" type="number" min="0" step="0.001" bind:value={o.pay}/></td>
     <td class="w-28"><Input aria-label="Charge per unit" type="number" min="0" step="0.001" bind:value={o.charge}/></td>
     <td class="num whitespace-nowrap">{qtyText(t.monthQty, o.unit)}<div class="label">{qtyText(t.dayQty, o.unit)} a day</div>{#if real !== undefined}<div class={['text-xs', Math.round(real * 1000) < t.dayQty ? 'text-destructive' : 'text-emerald-700']} title={`What their work entries of the last ${span} days gave per day worked`}>did {qtyText(Math.round(real * 1000), o.unit)} a day</div>{/if}</td>
     <td class="num whitespace-nowrap font-medium text-amber-800">{t.unitCost ? `${money(t.unitCost)} / ${outputUnits[o.unit]}` : '—'}<div class="label font-normal">{money(t.costPaise)} a month</div></td>
     <td class={['num whitespace-nowrap font-medium', t.profitPaise < 0 ? 'text-destructive' : 'text-emerald-700']}>{o.charge ? money(t.profitPaise) : '—'}{#if o.charge}<div class="label font-normal">{percent(t.marginBps)} of {money(t.chargePaise)}</div>{/if}</td>
     {#if writable}<td><Button type="button" size="icon" variant="ghost" aria-label="Remove work" onclick={() => v!.outputs.splice(i, 1)}><Trash2/></Button></td>{/if}
    </tr>{/each}
   </tbody></Table.Root></div>{:else}<p class="label">No work yet. Add what {employee.name} makes, such as Polish in grams or Filing in pieces.</p>{/if}
   {#if totals.shareBps > 10000}<p class="text-destructive text-sm" role="alert">The shares of time add up to {percent(totals.shareBps)}; keep them at 100% or less.</p>
   {:else if totals.idleShare > 0 && v.outputs.length}<p class="rounded-md bg-amber-50 px-3 py-2 text-sm text-amber-900">{percent(Math.round(totals.idleShare * 10000))} of the working time is on no work: {money(totals.idlePaise)} a month is paid for it all the same.</p>{/if}
   {#if writable}<div class="flex flex-wrap gap-2"><Button type="button" size="sm" variant="outline" onclick={() => addOutput()}><Plus data-icon="inline-start"/>Work</Button>
    {#each missing as t (t.id)}<Button type="button" size="sm" variant="ghost" title="Unit, pay and charge from the template, its process type and their latest work" onclick={() => addOutput(t)}><Hammer data-icon="inline-start"/>{t.name}</Button>{/each}</div>{/if}
  </fieldset>

  <!-- The cost sheet, step by step, and the real work beside it. -->
  <section class="grid min-w-0 gap-4 lg:grid-cols-2" aria-label="Cost sheet">
   <dl class="grid content-start gap-1.5 rounded-lg border border-t-4 border-t-rose-600 bg-white p-3 text-sm">
    <h4 class="mb-1 font-semibold text-rose-700">Cost sheet</h4>
    {#each current.costs.filter(l => l.amountPaise) as l (l.id)}<div class="sum-row"><dt>{l.name || 'Cost'} <span class="label">{money(l.amountPaise)} {costPers[l.per]}</span></dt><dd>{money(costPerMonth(l, totals.days))}</dd></div>{/each}
    <div class="sum-row border-t pt-1.5 font-medium"><dt>= Fixed costs a month</dt><dd>{money(totals.fixedPaise)}</dd></div>
    {#if totals.payPaise}<div class="sum-row"><dt>+ Piece pay a month</dt><dd>{money(totals.payPaise)}</dd></div>{/if}
    <div class="sum-row border-t pt-1.5 text-base font-semibold text-rose-700"><dt>= Costs a month</dt><dd>{money(totals.monthPaise)}</dd></div>
    <div class="sum-row"><dt>÷ {totals.days} working days</dt><dd>{money(totals.dayPaise)} a day</dd></div>
    <div class="sum-row"><dt>÷ {totals.hours.toLocaleString('en-IN', { maximumFractionDigits: 2 })} hours</dt><dd>{money(totals.hourPaise)} an hour</dd></div>
    {#each current.outputs as o, i (o.id)}{const t = $derived(totals.outputs[i])}{#if t.monthQty}<div class="sum-row mt-1 rounded-md bg-muted px-2 py-1.5"><dt>{o.name || 'Work'}: {percent(Math.round(t.share * 10000))} of the fixed costs{t.payPaise ? ' + its pay' : ''} = {money(t.costPaise)} ÷ {qtyText(t.monthQty, o.unit)}</dt><dd class="font-semibold text-amber-800">{money(t.unitCost)} / {outputUnits[o.unit]}</dd></div>{/if}{/each}
    {#if totals.chargePaise}<div class="sum-row border-t pt-1.5 text-blue-700"><dt>Charged to customers a month</dt><dd>{money(totals.chargePaise)}</dd></div>
     <div class={['sum-row text-base font-semibold', totals.profitPaise < 0 ? 'text-destructive' : 'text-emerald-700']}><dt>Profit a month (charged − costs)</dt><dd>{money(totals.profitPaise)}</dd></div>{/if}
   </dl>
   <div class="grid content-start gap-2 rounded-lg border bg-white p-3 text-sm">
    <div class="flex flex-wrap items-center justify-between gap-2"><h4 class="font-semibold">What their work entries did</h4>
     <ToggleGroup.Root type="single" variant="outline" size="sm" value={String(span)} onValueChange={v=>{if(v)span=Number(v)}} aria-label="Period">{#each [30, 90, 365] as d (d)}<ToggleGroup.Item value={String(d)} class="h-7 px-2 text-xs">{d === 365 ? 'A year' : `${d} days`}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
    {#if actual.works}
     <p class="label">{actual.works} work{actual.works === 1 ? '' : 's'} on {actual.days} day{actual.days === 1 ? '' : 's'} from {actual.start} · they earned {money(actual.paise)}, {money(Math.round(actual.paise / Math.max(1, actual.days)))} a day worked.</p>
     <Table.Root class="w-full text-sm"><thead><tr class="label text-left"><th class="py-1 font-normal">Work</th><th class="num py-1 font-normal">Done</th><th class="num py-1 font-normal">A day worked</th><th class="num py-1 font-normal">Earned</th></tr></thead><tbody>
      {#each actual.rows as r (r.key)}<tr class="border-t border-dashed"><td class="py-1.5">{r.name}<div class="label">{r.works} work{r.works === 1 ? '' : 's'} on {r.days} day{r.days === 1 ? '' : 's'}</div></td>
       <td class="num py-1.5">{[r.mg ? grams(r.mg) : '', r.pieces ? `${r.pieces} pcs` : ''].filter(Boolean).join(' · ') || '—'}</td>
       <td class="num py-1.5">{[r.mg ? grams(Math.round(r.mg / actual.days)) : '', r.pieces ? `${(r.pieces / actual.days).toLocaleString('en-IN', { maximumFractionDigits: 1 })} pcs` : ''].filter(Boolean).join(' · ') || '—'}</td>
       <td class="num py-1.5">{money(r.paise)}</td></tr>{/each}
     </tbody></Table.Root>
     <p class="label">At the fixed costs above, {actual.span} days cost about {money(Math.round(totals.fixedPaise * actual.span / 30))} besides what the works earned.</p>
     {#if writable && v.outputs.some(o => perDay(o.templateId, o.unit) !== undefined)}<Button type="button" size="sm" variant="outline" class="justify-self-start" onclick={useActual}><Wand2 data-icon="inline-start"/>Use what they did as a day's work</Button>{/if}
    {:else}<p class="label">No work entries for {employee.name} in the last {span} days. Their works fill this in, and the estimate can then take its quantities from them.</p>{/if}
   </div>
  </section>

  <fieldset class="form-card min-w-0" disabled={!writable}>
   <label class="field"><span class="label">Notes</span><Textarea maxlength={2000} rows={2} bind:value={v.notes}/></label>
  </fieldset>
 {:else}
  <p class="label">No cost estimate for {employee.name} yet.{writable ? ' Start a new version: what they cost a month and the work they give.' : ''}</p>
 {/if}
 {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
 {#if writable}<div class="flex flex-wrap items-center gap-3">
  <Button type="button" disabled={busy || !dirty} onclick={() => save()}><Check data-icon="inline-start"/>{busy ? 'Saving…' : 'Save cost estimate'}</Button>
  <label class="flex items-center gap-2"><Checkbox bind:checked={auto}/>Auto-save</label>
  <span class="label">{busy ? 'Saving…' : dirty ? (auto ? 'Saving in a moment…' : 'Unsaved changes') : savedAt ? `All changes saved · ${savedAt}` : 'All changes saved'}</span>
 </div>{/if}
</div>
