<script lang="ts">
 import { Calculator, ExternalLink, Package, UserRound } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import * as Tabs from '$lib/components/ui/tabs';
 import Combobox from './Combobox.svelte';
 import Marginer from './Marginer.svelte';
 import EmployeeCost from './EmployeeCost.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { route, go } from '$lib/router.svelte';
 import { searchRecords } from '$lib/api';
 import { canWrite, employeeCostTotals, isAffiliate, marginTotals, money, outputUnits, type ERPRecord } from '$lib/types';
 // The cost marginer's own page, in two parts. Products: choose a product of the metal the app works in (/marginer?product=<id>), then its
 // cost estimates. Employees (/marginer?for=employees, or ?employee=<id>): what one employee costs and the work they give, so each gram,
 // piece or hour of their work has a cost.
 let { store, writable }: { store: WorkspaceStore; writable: boolean } = $props();
 let part = $derived(route.query.has('employee') || route.query.get('for') === 'employees' ? 'employees' : 'products');
 let products = $derived(store.view.filter(r => r.kind === 'products'));
 let chosen = $derived(route.query.get('product') ?? '');
 let product = $derived(products.find(p => p.id === chosen));
 const primary = (p: ERPRecord) => p.marginers?.find(m => m.primary) ?? p.marginers?.[0];
 let options = $derived(products.map(p => { const m = primary(p), t = m ? marginTotals(m) : null; return { value: p.id, label: p.name, hint: [p.code, p.category, t ? `cash ${money(t.cashBeforeGst)} · ${money(t.cashPrice)} with GST` : 'no estimate yet'].filter(Boolean).join(' · '), text: `${p.name} ${p.code} ${p.qrCode} ${p.category}`, exact: [p.qrCode, p.code] }; }));
 // Products with an estimate, for a quick start.
 let estimated = $derived(products.filter(p => p.marginers?.length).slice(0, 24));
 let pick = $state('');
 $effect(() => { pick = chosen; });
 const open = (id: string) => { if (id) go(`/marginer?product=${id}`); };

 // Employees (affiliate partners earn commission, not wages, so they are left out).
 let employees = $derived(store.records.filter(r => r.kind === 'employees' && !isAffiliate(r)));
 let personId = $derived(route.query.get('employee') ?? '');
 let person = $derived(employees.find(e => e.id === personId));
 const mainCost = (e: ERPRecord) => e.employeeCosts?.find(x => x.primary) ?? e.employeeCosts?.[0];
 let people = $derived(employees.map(e => { const m = mainCost(e), t = m ? employeeCostTotals(m) : null; return { value: e.id, label: e.name, hint: [e.code, e.phones[0], t ? `${money(t.monthPaise)} a month` : 'no estimate yet'].filter(Boolean).join(' · '), text: `${e.name} ${e.code} ${e.phones.join(' ')}`, exact: [e.code] }; }));
 let costed = $derived(employees.filter(e => e.employeeCosts?.length).slice(0, 24));
 let pickPerson = $state('');
 $effect(() => { pickPerson = personId; });
 const openPerson = (id: string) => { if (id) go(`/marginer?employee=${id}`); };
 let peopleWritable = $derived(canWrite(store.user?.role ?? '', 'employees'));
</script>
<div class="grid gap-4">
 <Tabs.Root value={part} onValueChange={v => go(v === 'employees' ? '/marginer?for=employees' : '/marginer')}>
  <Tabs.List variant="line" class="h-auto w-full justify-start border-b bg-transparent p-0" aria-label="Cost marginer">
   {#each [['products', 'Products', Package], ['employees', 'Employees', UserRound]] as const as [value, label, Icon] (value)}
    <Tabs.Trigger {value} class="flex-none px-3 py-2 text-sm font-medium"><Icon class="size-4"/>{label}</Tabs.Trigger>
   {/each}
  </Tabs.List>
 </Tabs.Root>
 {#if part === 'products'}
  <section class="grid gap-3 rounded-2xl border bg-white p-4">
   <div class="flex flex-wrap items-end gap-3">
    <div class="field min-w-64 flex-1"><span class="label">Product ({store.metal})</span><Combobox label="Product" placeholder="Name, code or QR code" {options} search={q => searchRecords(q, 'products').then(rows => rows.map(x => x.id))} bind:value={pick} onchange={open}/></div>
    {#if product}<Button variant="outline" href={`/products/${product.id}`}><ExternalLink data-icon="inline-start"/>Open product</Button>{/if}
   </div>
   {#if !product}<p class="label">Cost estimates in versions: cost lines by weight or pieces in groups you arrange by dragging, material and other costs, and the cash and debit price with their margins, without and with GST. Changes save by themselves.</p>
    {#if estimated.length}<div class="flex flex-wrap gap-2">{#each estimated as p (p.id)}{const t = $derived(marginTotals(primary(p)!))}<Button variant="outline" size="sm" class="h-auto py-1.5" title="Cash price with GST" onclick={() => open(p.id)}><Calculator data-icon="inline-start"/>{p.name}<span class="font-normal opacity-75">{money(t.cashPrice)}</span></Button>{/each}</div>{/if}
   {/if}
  </section>
  <!-- The product's marginer sits on the page itself: its parts are cards of their own. -->
  {#if product}{#key product.id}<section class="grid min-w-0 gap-3"><h2 class="text-lg font-semibold">{product.name} <span class="label text-sm font-normal">· {product.code}{product.category ? ` · ${product.category}` : ''}</span></h2><Marginer {product} records={store.records} {store} {writable}/></section>{/key}
  {:else if chosen}<p>This product was not found in {store.metal.toLowerCase()}. It may be of another metal or deleted.</p>{/if}
 {:else}
  <section class="grid gap-3 rounded-2xl border bg-white p-4">
   <div class="flex flex-wrap items-end gap-3">
    <div class="field min-w-64 flex-1"><span class="label">Employee</span><Combobox label="Employee" placeholder="Name, code or phone" options={people} bind:value={pickPerson} onchange={openPerson}/></div>
    {#if person}<Button variant="outline" href={`/employees/${person.id}`}><ExternalLink data-icon="inline-start"/>Open employee</Button>{/if}
   </div>
   {#if !person}<p class="label">What one employee costs the business in a month (salary, food, room, a yearly bonus, a daily allowance…) and the work they give in a day, so every gram, piece or hour of their work has a cost and, at the rate you charge for it, a profit. Their work entries show beside it how much work they really give. Versions, and changes save by themselves.</p>
    {#if costed.length}<div class="flex flex-wrap gap-2">{#each costed as e (e.id)}{const m = $derived(mainCost(e)!)}{const t = $derived(employeeCostTotals(m))}<Button variant="outline" size="sm" class="h-auto py-1.5" title="Costs a month" onclick={() => openPerson(e.id)}><UserRound data-icon="inline-start"/>{e.name}<span class="font-normal opacity-75">{money(t.monthPaise)}{m.outputs[0] && t.outputs[0].unitCost ? ` · ${money(t.outputs[0].unitCost)} / ${outputUnits[m.outputs[0].unit]}` : ''}</span></Button>{/each}</div>
    {:else if !employees.length}<p class="label">No employees yet. Add them under Employees first.</p>{/if}
   {/if}
  </section>
  {#if person}{#key person.id}<section class="grid min-w-0 gap-3"><h2 class="text-lg font-semibold">{person.name} <span class="label text-sm font-normal">· {person.code}{person.phones[0] ? ` · ${person.phones[0]}` : ''}</span></h2><EmployeeCost employee={person} {store} writable={peopleWritable}/></section>{/key}
  {:else if personId}<p>This employee was not found. They may have been deleted or settled.</p>{/if}
 {/if}
</div>
