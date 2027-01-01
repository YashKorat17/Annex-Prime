<script lang="ts">
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { money, processProgress, processStatuses, processTemplate, selfCustomer, selfLabel, stepEmployees, rateBasis, rateText, flatRate, unitsPaise, type Company, type Metal } from '$lib/types';
 import type { StepProduct, Steps } from '$lib/workform.svelte';
 // A work's optional link to a product's process, as in Annex Enterprise. Picking the process starts it: saving the work puts it in
 // process. Ticking "Finished" finishes it; left unticked (a process split among workers, two employees each doing part of a wax job's
 // pieces) it stays in process for the next worker's work. Only products of the work's metal with a step still open are offered, and only their open steps, those on the
 // work's template first; the step the work is already linked to always shows.
 // did: what this work did (net weight, pieces) and amountPaise what it comes to, so the step shows what the customer pays for this work
 // and the profit on it. own: what the work's own prices for the customer come to (see ProcessPrices); undefined, the step's rate charges it.
 // products: those with a step still open; loading: they are still on their way, so none having an open process is not said yet. told: the
 // steps of the chosen product, asked for as it is chosen (workform.svelte.ts): undefined until they are here.
 let { products: offered, loading = false, told, employeeName, company, metal, templateId, linked = '', processId = $bindable(''), productId = $bindable(''), markDone = $bindable(false), did = { mg: 0, pcs: 0 }, own = undefined, amountPaise = 0 }:
  { products: StepProduct[]; loading?: boolean; told?: Steps | null; employeeName: (id: string) => string; company: Company; metal: Metal; templateId: string; linked?: string; processId?: string; productId?: string; markDone?: boolean; did?: { mg: number; pcs: number }; own?: number; amountPaise?: number } = $props();
 let product = $derived(told?.product.metal === metal ? told.product : undefined);
 // The work's own product stays in the list when all of its steps are done.
 let products = $derived<StepProduct[]>(product && !offered.some(p => p.id === productId) ? [{ id: product.id, code: product.code, name: product.name, ...processProgress(product) }, ...offered] : offered);
 let steps = $derived.by(() => {
  const open = (product?.processes ?? []).filter(p => p.status !== 'done' || p.id === linked || p.id === processId);
  const same = templateId ? open.filter(p => p.templateId === templateId) : [];
  return same.length ? [...same, ...open.filter(p => p.id === linked && !same.includes(p))] : open;
 });
 let step = $derived(product?.processes?.find(p => p.id === processId));
 let others = $derived(step ? told?.works[step.id]?.others ?? 0 : 0);
 const templateName = (id?: string) => processTemplate(company, { templateId: id })?.name ?? '';
 const customerName = (id?: string) => id === selfCustomer ? selfLabel : id ? told?.customers[id] ?? '' : '';
 // The step's rates and this work's share of what the customer pays: on a template, the customer's rates × what this work did; on none,
 // the step's price, shared among its works.
 let basis = $derived(rateBasis(company, { templateId: step?.templateId }));
 let billed = $derived(!step || step.customerId === selfCustomer ? 0 : own !== undefined ? own : flatRate(basis) ? step.ratePaise ?? 0 : unitsPaise(basis, did, step));
 // A customer pays for the step (its own, else the product's): saving asks how (see ProcessPrices).
 let paid = $derived(!!step && !!(step.customerId || product?.customerId) && (step.customerId || product?.customerId) !== selfCustomer);
 // Linked to a step on another template than this work's: worth a second look.
 let mismatch = $derived(!!step?.templateId && !!templateId && step.templateId !== templateId);
 function pickProduct(id: string) { productId = id; processId = ''; }
</script>
<div class="grid gap-3">
 <div class="grid gap-3 sm:grid-cols-2">
  <label class="field"><span class="label">Product (optional)</span><NativeSelect class="w-full" value={productId} onchange={e => pickProduct(e.currentTarget.value)}>
   <option value="">None</option>
   {#each products as p (p.id)}<option value={p.id}>{p.name} · {p.code} ({p.done}/{p.total} done)</option>{/each}
  </NativeSelect></label>
  {#if productId && told === undefined}<label class="field"><span class="label">Process</span><NativeSelect class="w-full" disabled><option>Reading…</option></NativeSelect></label>
  {:else if product}<label class="field"><span class="label">Process</span><NativeSelect class="w-full" bind:value={processId}>
   <option value="">None</option>
   {#each steps as p (p.id)}<option value={p.id}>{p.code ? `${p.code} · ` : ''}{p.name}{templateName(p.templateId) ? ` · ${templateName(p.templateId)}` : ''}{customerName(p.customerId) ? ` · for ${customerName(p.customerId)}` : ''} · {processStatuses[p.status]}</option>{/each}
  </NativeSelect>{#if !steps.length}<span class="label">No open processes on this product.</span>{/if}</label>{/if}
 </div>
 {#if !products.length && !loading}<p class="label">No {metal.toLowerCase()} product has an open process. Add processes on the Processes page or a product’s page.</p>{/if}
 {#if product && step}
  <div class="grid gap-2 rounded-lg border bg-muted/30 p-3 text-sm">
   <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
    <span class="font-semibold">{product.code}</span><span class="text-muted-foreground">{product.name}</span><span class="text-muted-foreground">→</span><span class="font-semibold">{step.name}</span>
    {#if templateName(step.templateId)}<span class="rounded-full border bg-white px-2 py-0.5 text-xs font-medium">{templateName(step.templateId)}</span>{/if}
    {#if customerName(step.customerId)}<span class="rounded-full border bg-white px-2 py-0.5 text-xs font-medium">For {customerName(step.customerId)}</span>{/if}
    <span class={['rounded-full border px-2 py-0.5 text-xs font-medium', step.status === 'done' ? 'border-emerald-500/50 bg-emerald-500/15 text-emerald-700' : 'bg-white']}>{processStatuses[step.status]}</span>
    {#if stepEmployees(step).length}<span class="rounded-full border bg-white px-2 py-0.5 text-xs font-medium">Given to {stepEmployees(step).map(employeeName).filter(Boolean).join(', ') || 'removed employees'}</span>{/if}
    {#if step.ratePaise || step.pieceRatePaise}<span class="rounded-full border bg-white px-2 py-0.5 text-xs font-medium" title="What the customer pays">{step.customerId === selfCustomer ? 'Worth' : 'Customer rate'} {rateText(basis, step.ratePaise, step.pieceRatePaise)}</span>{/if}
    {#if others}<span class="rounded-full border bg-white px-2 py-0.5 text-xs font-medium">{others} other work {others === 1 ? 'entry' : 'entries'} so far</span>{/if}
   </div>
   {#if step.customerId !== selfCustomer && (billed || amountPaise)}<p class="text-xs tabular-nums"><span class="font-medium">This work:</span> the customer pays {money(billed)}{own !== undefined ? ' at this work’s own prices' : flatRate(basis) ? ' for the whole step (shared among its works)' : ''} · the work comes to {money(amountPaise)} · <span class={['font-semibold', billed - amountPaise < 0 ? 'text-red-700' : 'text-emerald-700']}>profit {money(billed - amountPaise)}</span></p>{/if}
   {#if paid}<p class="label">Saving asks how the customer pays for this work: at the process's rate, or each entry at its own price.</p>{/if}
   {#if mismatch}<p class="text-xs font-medium text-amber-700">⚠ This process is on the “{templateName(step.templateId)}” template, not this work's. Check it is the right one.</p>{/if}
   <label class="flex cursor-pointer items-start gap-2 text-xs"><Checkbox class="mt-0.5" bind:checked={markDone}/>
    <span><span class="font-medium">Finished</span><span class="label block">{markDone ? 'Saving marks the process done.' : 'Saving starts the process: it stays in process, so the next work (another worker’s too) can link here and finish it.'}</span></span></label>
  </div>
 {/if}
</div>
