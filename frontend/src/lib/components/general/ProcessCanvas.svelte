<script lang="ts">
 import { ZoomIn, ZoomOut, Maximize2, UserRound, Workflow, HardHat, ChevronRight, ChevronDown, Plus } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { money, grams, processStatuses, processTemplate, rateText, hasRates, selfCustomer, selfLabel, stepEmployees, workUnits, type ERPRecord, type Process, type ProcessJob, type StepFigures, type StepRates, processPill as pill, profitTone as signed } from '$lib/types';
 // The process tree as a canvas, left to right: the customer, the processes they gave (one a product made for them), each process's steps
 // in order, and the employees who handle each step, with what each did (works, grams, pieces) and what it came to. The open process
 // (current) is drawn out; the customer's others fold to one node and open in place or on their own page. Drag the empty space to move
 // around; zoom with the buttons. addWork: the link a step's employee node offers to add their next work, when works may be added.
 let { store, customerId, jobs, current, addWork }: { store: WorkspaceStore; customerId: string; jobs: ProcessJob[]; current: string; addWork?: (job: ProcessJob, step: Process, employee: string) => string } = $props();
 let unfolded = $state<string[]>([]); let zoom = $state(1); let box = $state<HTMLDivElement>();
 const shown = (j: ProcessJob) => j.key === current || unfolded.includes(j.key);
 const fold = (j: ProcessJob) => unfolded = unfolded.includes(j.key) ? unfolded.filter(k => k !== j.key) : [...unfolded, j.key];
 let party = $derived(customerId && customerId !== selfCustomer ? store.records.find(r => r.kind === 'customers' && r.id === customerId) : undefined);
 let who = $derived(customerId === selfCustomer ? selfLabel : customerId ? party?.name ?? 'A removed customer' : 'For stock');
 let totals = $derived(jobs.reduce((t, j) => ({ billed: t.billed + j.totalPaise, cost: t.cost + j.costPaise, profit: t.profit + j.profitPaise }), { billed: 0, cost: 0, profit: 0 }));
 const employee = (id: string) => store.records.find(r => r.kind === 'employees' && r.id === id);
 // A step's hands: its group and whoever has a work on it, each with their works and what those did.
 function hands(p: Process, f: StepFigures) {
  const ids = [...new Set([...stepEmployees(p), ...f.works.map(w => w.customerId)])];
  return ids.map(id => { const works = f.works.filter(w => w.customerId === id); return { id, name: employee(id)?.name ?? works[0]?.customerName ?? 'A removed employee', works, mg: works.reduce((s, w) => s + workUnits(w).mg, 0), pcs: works.reduce((s, w) => s + workUnits(w).pcs, 0), amount: works.reduce((s, w) => s + w.amountPaise, 0) }; });
 }
 // What a step's employees are paid, as rates a gram and a piece.
 const paidRates = (p: Process): StepRates => ({ ratePaise: p.employeeRatePaise, rateMilli: p.employeeRateMilli, pieceRatePaise: p.employeePieceRatePaise, pieceRateMilli: p.employeePieceRateMilli });
 // A node's card: colours, width and the left bar's colour come per node (the component's own CSS would win over them).
 const node = 'shrink-0 rounded-lg border border-l-4 px-3 py-2.5 shadow-sm';
 const tone: Record<string, string> = { pending: 'border-l-muted-foreground/40', 'in-process': 'border-l-amber-500', done: 'border-l-emerald-500' };
 // Dragging the background scrolls the canvas; a press on a link or button stays a click.
 let drag = $state<{ x: number; y: number; left: number; top: number } | null>(null);
 function down(e: PointerEvent) { if (!box || (e.target as HTMLElement).closest('a,button,select,input')) return; drag = { x: e.clientX, y: e.clientY, left: box.scrollLeft, top: box.scrollTop }; box.setPointerCapture(e.pointerId); }
 function move(e: PointerEvent) { if (!drag || !box) return; box.scrollLeft = drag.left - (e.clientX - drag.x); box.scrollTop = drag.top - (e.clientY - drag.y); }
 function up(e: PointerEvent) { drag = null; box?.releasePointerCapture?.(e.pointerId); }
 const step = (by: number) => zoom = Math.min(1.5, Math.max(0.5, Math.round((zoom + by) * 10) / 10));
</script>
{#snippet units(mg: number, pcs: number)}{[mg ? grams(mg) : '', pcs ? `${pcs.toLocaleString('en-IN')} pcs` : ''].filter(Boolean).join(' · ') || 'Nothing yet'}{/snippet}
<div class="relative rounded-lg border bg-[radial-gradient(circle,#e4e4e7_1px,transparent_1px)] [background-size:16px_16px]">
 <div class="no-print absolute top-2 right-2 z-10 flex items-center gap-0.5 rounded-md border bg-white p-0.5 shadow-sm">
  <Button variant="ghost" size="icon-sm" aria-label="Zoom out" disabled={zoom <= 0.5} onclick={() => step(-0.1)}><ZoomOut/></Button>
  <span class="label w-10 text-center tabular-nums">{Math.round(zoom * 100)}%</span>
  <Button variant="ghost" size="icon-sm" aria-label="Zoom in" disabled={zoom >= 1.5} onclick={() => step(0.1)}><ZoomIn/></Button>
  <Button variant="ghost" size="icon-sm" aria-label="Actual size" onclick={() => zoom = 1}><Maximize2/></Button>
 </div>
 <div bind:this={box} class={['max-h-[70vh] min-h-64 overflow-auto p-6 select-none', drag ? 'cursor-grabbing' : 'cursor-grab']} role="region" aria-label="Process tree" onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up}>
  <div class="tree w-max" style:zoom={zoom}>
   <div class="branch">
    <!-- The customer -->
    <div class={[node, "w-56 border-black border-l-black bg-black text-white"]}>
     <div class="flex items-center gap-1.5 text-[11px] text-white/70"><UserRound class="size-3.5"/>{customerId === selfCustomer ? 'The company itself' : customerId ? 'Customer' : 'No customer'}</div>
     {#if party}<a class="mt-0.5 block truncate font-semibold hover:underline" href={`/customers/${party.id}`}>{who}</a>{:else}<p class="mt-0.5 truncate font-semibold">{who}</p>{/if}
     {#if party?.phones?.[0]}<p class="text-xs text-white/70">{party.phones[0]}</p>{/if}
     <p class="mt-1.5 text-xs text-white/80">{jobs.length} process{jobs.length === 1 ? '' : 'es'}{customerId !== selfCustomer ? ` · pays ${money(totals.billed)}` : ''}</p>
     <p class="text-xs text-white/80">Works {money(totals.cost)} · <span class="font-semibold text-white">profit {money(totals.profit)}</span></p>
    </div>
    <ul class="kids">
     {#each jobs as j (j.key)}{const open=$derived(shown(j))}
      <li><div class="branch">
       <!-- A process: one product made for this customer -->
       <div class={[node, 'w-60 bg-white', tone[j.status], j.key === current && 'ring-2 ring-black/80']}>
        <div class="flex items-center justify-between gap-2"><span class="flex items-center gap-1 text-[11px] text-muted-foreground"><Workflow class="size-3.5"/>Process</span><span class={['rounded px-1.5 py-0.5 text-[10px] font-medium', pill[j.status]]}>{processStatuses[j.status]}</span></div>
        <a class="mt-0.5 block truncate font-semibold hover:underline" href={j.href} title={j.key === current ? 'This process' : 'Open this process'}>{j.product.name}</a>
        <p class="truncate font-mono text-[10px] text-muted-foreground">{j.product.code}</p>
        <div class="mt-1.5 flex items-center gap-2"><div class="h-1.5 flex-1 overflow-hidden rounded-full bg-muted"><div class="h-full rounded-full bg-emerald-500" style:width={`${Math.round(j.done / j.steps.length * 100)}%`}></div></div><span class="text-[11px] tabular-nums">{j.done}/{j.steps.length}</span></div>
        <p class="mt-1 text-xs tabular-nums">{customerId !== selfCustomer ? `Pays ${money(j.totalPaise)} · ` : ''}Works {money(j.costPaise)}</p>
        <p class={['text-xs font-semibold tabular-nums', signed(j.profitPaise)]}>Profit {money(j.profitPaise)}</p>
        {#if j.key !== current}<button type="button" class="mt-1 flex items-center gap-0.5 text-[11px] text-muted-foreground hover:text-black" aria-expanded={open} onclick={() => fold(j)}>{#if open}<ChevronDown class="size-3"/>Fold its steps{:else}<ChevronRight class="size-3"/>Show its {j.steps.length} step{j.steps.length === 1 ? '' : 's'}{/if}</button>{/if}
       </div>
       {#if open}<ul class="kids">
        {#each j.steps as p, i (p.id)}{const f=$derived(j.figures.get(p.id)!)}{const tpl=$derived(processTemplate(store.company,p))}{const team=$derived(hands(p,f))}{const paid=$derived(paidRates(p))}
         <li><div class="branch">
          <!-- A step, in order -->
          <div class={[node, 'w-60 bg-white', tone[p.status]]}>
           <div class="flex items-center justify-between gap-2"><span class="truncate font-mono text-[10px] text-muted-foreground">{i + 1} · {p.code}</span><span class={['rounded px-1.5 py-0.5 text-[10px] font-medium', pill[p.status]]}>{processStatuses[p.status]}</span></div>
           <p class="mt-0.5 truncate font-semibold" title={p.name}>{p.name}</p>
           <p class="truncate text-[11px] text-muted-foreground">{tpl ? tpl.name : 'No template · a price for the step'}</p>
           {#if hasRates(p) || hasRates(paid)}<p class="mt-1 truncate text-[11px] tabular-nums" title="Customer's rate · employee's rate">{rateText(f.basis, p)} · {rateText(f.basis, paid)}</p>{/if}
           <p class="text-xs tabular-nums">{p.customerId !== selfCustomer ? `Pays ${money(f.billedPaise)} · ` : ''}{f.planned && f.costPaise ? 'Planned' : 'Works'} {money(f.costPaise)}</p>
           <p class={['text-xs font-semibold tabular-nums', signed(f.profitPaise)]}>Profit {money(f.profitPaise)}</p>
          </div>
          <ul class="kids">
           {#each team as h (h.id)}
            <li><div class={[node, "w-52 bg-white border-l-sky-500"]}>
             <div class="flex items-center gap-1 text-[11px] text-muted-foreground"><HardHat class="size-3.5"/>Employee</div>
             <a class="block truncate font-semibold hover:underline" href={`/employees/${h.id}`}>{h.name}</a>
             <p class="text-xs tabular-nums">{h.works.length} work{h.works.length === 1 ? '' : 's'} · {@render units(h.mg, h.pcs)}</p>
             {#if h.works.length}<p class="text-xs font-medium tabular-nums">{money(h.amount)}</p>{/if}
             {#if addWork && p.status !== 'done'}<a class="mt-1 inline-flex items-center gap-0.5 text-[11px] font-medium hover:underline" href={addWork(j, p, h.id)}><Plus class="size-3"/>Add work</a>{/if}
            </div></li>
           {:else}<li><div class={[node, "w-52 border-dashed bg-white/70 border-l-muted-foreground/30 text-muted-foreground"]}><p class="text-xs">Not given to anyone yet</p></div></li>{/each}
          </ul>
         </div></li>
        {/each}
       </ul>{/if}
      </div></li>
     {/each}
    </ul>
   </div>
  </div>
 </div>
</div>

<style>
 /* A tree left to right: each branch is a node and its children; lines join a node to its children's column. */
 .branch { display: flex; align-items: center; }

 .kids { position: relative; display: flex; flex-direction: column; justify-content: center; margin: 0; padding: 0 0 0 1.5rem; list-style: none; }
 .kids::before { content: ''; position: absolute; left: 0; top: 50%; width: 1.5rem; border-top: 1.5px solid #a1a1aa; }
 .kids > li { position: relative; padding: 0.375rem 0 0.375rem 1.5rem; }
 .kids > li::before { content: ''; position: absolute; left: 0; top: 50%; width: 1.5rem; border-top: 1.5px solid #a1a1aa; }
 .kids > li::after { content: ''; position: absolute; left: 0; top: 0; bottom: 0; border-left: 1.5px solid #a1a1aa; }
 .kids > li:first-child::after { top: 50%; }
 .kids > li:last-child::after { bottom: 50%; }
 .kids > li:only-child::after { display: none; }
</style>
