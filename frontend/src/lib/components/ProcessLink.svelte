<script lang="ts">
 import { money, processProgress, processStatuses, processTemplate, selfCustomer, selfLabel, type Company, type ERPRecord, type Metal } from '$lib/types';
 // A work's optional link to a product's process, as in Annex Enterprise. Picking the process starts it: saving the work puts it in
 // process. Ticking "Finished" finishes it; left unticked (a process split among workers, two employees each doing part of a wax job's
 // pieces) it stays in process for the next worker's work. Only products of the work's metal with a step still open are offered, and only their open steps, those on the
 // work's template first; the step the work is already linked to always shows.
 let { records, company, metal, templateId, linked = '', workId = '', processId = $bindable(''), productId = $bindable(''), markDone = $bindable(false) }:
  { records: ERPRecord[]; company: Company; metal: Metal; templateId: string; linked?: string; workId?: string; processId?: string; productId?: string; markDone?: boolean } = $props();
 let products = $derived(records.filter(r => r.kind === 'products' && r.metal === metal && (r.id === productId || (r.processes ?? []).some(p => p.status !== 'done'))));
 let product = $derived(products.find(p => p.id === productId));
 let steps = $derived.by(() => {
  const open = (product?.processes ?? []).filter(p => p.status !== 'done' || p.id === linked || p.id === processId);
  const same = templateId ? open.filter(p => p.templateId === templateId) : [];
  return same.length ? [...same, ...open.filter(p => p.id === linked && !same.includes(p))] : open;
 });
 let step = $derived(product?.processes?.find(p => p.id === processId));
 let others = $derived(step ? records.filter(r => r.kind === 'works' && r.processId === step.id && r.id !== workId).length : 0);
 const templateName = (id?: string) => processTemplate(company, { templateId: id })?.name ?? '';
 const customerName = (id?: string) => id === selfCustomer ? selfLabel : id ? records.find(r => r.kind === 'customers' && r.id === id)?.name ?? '' : '';
 const employeeName = (id?: string) => id ? records.find(r => r.kind === 'employees' && r.id === id)?.name ?? '' : '';
 // Linked to a step on another template than this work's: worth a second look.
 let mismatch = $derived(!!step?.templateId && !!templateId && step.templateId !== templateId);
 function pickProduct(id: string) { productId = id; processId = ''; }
</script>
<div class="grid gap-3">
 <div class="grid gap-3 sm:grid-cols-2">
  <label class="field"><span class="label">Product (optional)</span><select class="select" value={productId} onchange={e => pickProduct(e.currentTarget.value)}>
   <option value="">None</option>
   {#each products as p (p.id)}{@const g=processProgress(p)}<option value={p.id}>{p.name} · {p.code} ({g.done}/{g.total} done)</option>{/each}
  </select></label>
  {#if product}<label class="field"><span class="label">Process</span><select class="select" bind:value={processId}>
   <option value="">None</option>
   {#each steps as p (p.id)}<option value={p.id}>{p.code ? `${p.code} · ` : ''}{p.name}{templateName(p.templateId) ? ` · ${templateName(p.templateId)}` : ''}{customerName(p.customerId) ? ` · for ${customerName(p.customerId)}` : ''} · {processStatuses[p.status]}</option>{/each}
  </select>{#if !steps.length}<span class="label">No open processes on this product.</span>{/if}</label>{/if}
 </div>
 {#if !products.length}<p class="label">No {metal.toLowerCase()} product has an open process. Add processes on the Processes page or a product’s page.</p>{/if}
 {#if product && step}
  <div class="grid gap-2 rounded-lg border bg-muted/30 p-3 text-sm">
   <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
    <span class="font-semibold">{product.code}</span><span class="text-muted-foreground">{product.name}</span><span class="text-muted-foreground">→</span><span class="font-semibold">{step.name}</span>
    {#if templateName(step.templateId)}<span class="rounded-full border bg-white px-2 py-0.5 text-xs font-medium">{templateName(step.templateId)}</span>{/if}
    {#if customerName(step.customerId)}<span class="rounded-full border bg-white px-2 py-0.5 text-xs font-medium">For {customerName(step.customerId)}</span>{/if}
    <span class={['rounded-full border px-2 py-0.5 text-xs font-medium', step.status === 'done' ? 'border-emerald-500/50 bg-emerald-500/15 text-emerald-700' : 'bg-white']}>{processStatuses[step.status]}</span>
    {#if employeeName(step.employeeId)}<span class="rounded-full border bg-white px-2 py-0.5 text-xs font-medium">Given to {employeeName(step.employeeId)}</span>{/if}
    {#if step.employeeRatePaise}<span class="rounded-full border bg-white px-2 py-0.5 text-xs font-medium" title="What the company pays the employee for this step">Employee rate {money(step.employeeRatePaise)}</span>{/if}
    {#if others}<span class="rounded-full border bg-white px-2 py-0.5 text-xs font-medium">{others} other work {others === 1 ? 'entry' : 'entries'} so far</span>{/if}
   </div>
   {#if mismatch}<p class="text-xs font-medium text-amber-700">⚠ This process is on the “{templateName(step.templateId)}” template, not this work's. Check it is the right one.</p>{/if}
   <label class="flex cursor-pointer items-start gap-2 text-xs"><input type="checkbox" class="mt-0.5" bind:checked={markDone}/>
    <span><span class="font-medium">Finished</span><span class="label block">{markDone ? 'Saving marks the process done.' : 'Saving starts the process: it stays in process, so the next work (another worker’s too) can link here and finish it.'}</span></span></label>
  </div>
 {/if}
</div>
