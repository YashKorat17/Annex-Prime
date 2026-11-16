<script lang="ts">
 import { Plus, Tags, X, Pencil, Save } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Card from '$lib/components/ui/card';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import RateFields from './RateFields.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { titleWords } from '$lib/validate';
 import { money, workTypes, processTemplate, rateBasis, rateText, flatRate, type ProcessType } from '$lib/types';
 // Process types, as in Annex Enterprise: a reusable catalogue of making steps (Wax, Diamond Sitting, Filing & Buff…), each optionally
 // linked to the work template that does it (Wax on pieces × rate and net weight × rate) and with its usual customer's and employee's rates
 // in that template's unit: a gram, a piece, both, or a price for the whole step on no template. Products get their steps from it; editing
 // or removing a type leaves the steps already on products as they are. Edit opens a row in place.
 let { store, writable }: { store: WorkspaceStore; writable: boolean } = $props();
 let types = $derived(store.company.processTypes ?? []);
 type Draft = { name: string; templateId: string; price?: number; piece?: number; cost?: number; costPiece?: number };
 const blank = (): Draft => ({ name: '', templateId: '' });
 let draft = $state<Draft>(blank()); let editing = $state(''); let edit = $state<Draft>(blank()); let error = $state(''); let busy = $state(false);
 const rupees = (paise?: number) => paise ? paise / 100 : undefined;
 const paise = (v?: number) => Math.round((v || 0) * 100);
 // A template of the same name (Wax for Wax) when none is picked.
 const sameName = (n: string) => (store.company.workTemplates ?? []).find(w => w.name.toLowerCase() === n.toLowerCase())?.id ?? '';
 // The steps of this name on products, and how many are pending, in process and done.
 const stepsOf = (t: ProcessType) => (store.records ?? []).filter(r => r?.kind === 'products').flatMap(r => (r?.processes ?? []).filter(p => p?.name === t.name));
 const tally = (t: ProcessType) => { const all = stepsOf(t); return { all: all.length, running: all.filter(p => p.status === 'in-process').length, done: all.filter(p => p.status === 'done').length }; };
 const typeOf = (d: Draft, id: string): ProcessType => { const n = titleWords(d.name); return { id, name: n, templateId: d.templateId || sameName(n), ratePaise: paise(d.price), pieceRatePaise: paise(d.piece), employeeRatePaise: paise(d.cost), employeePieceRatePaise: paise(d.costPiece) }; };
 function check(t: ProcessType, id = '') {
  if (t.name.length < 2) return 'Enter a process type name (at least 2 characters).';
  if (types.some(x => x.id !== id && x.name.toLowerCase() === t.name.toLowerCase())) return 'A process type with this name already exists.';
  return '';
 }
 async function save(list: ProcessType[], done?: () => void) {
  busy = true; error = '';
  try { toast.success((await store.saveProcessTypes(list)).message); done?.(); } catch (e) { error = (e as Error).message; } finally { busy = false; }
 }
 function add(e: SubmitEvent) { e.preventDefault(); const t = typeOf(draft, ''); if ((error = check(t))) return; void save([...types, t], () => draft = blank()); }
 function open(t: ProcessType) { editing = t.id; error = ''; edit = { name: t.name, templateId: t.templateId, price: rupees(t.ratePaise), piece: rupees(t.pieceRatePaise), cost: rupees(t.employeeRatePaise), costPiece: rupees(t.employeePieceRatePaise) }; }
 function keep() { const t = typeOf(edit, editing); if ((error = check(t, editing))) return; void save(types.map(x => x.id === editing ? t : x), () => editing = ''); }
 function remove(t: ProcessType) { void save(types.filter(x => x.id !== t.id)); }
 // The margin in a type's rates, in its unit.
 const margin = (t: ProcessType) => { const b = rateBasis(store.company, t); return [flatRate(b) || b.grams ? (t.ratePaise ?? 0) - (t.employeeRatePaise ?? 0) : null, b.pieces ? (t.pieceRatePaise ?? 0) - (t.employeePieceRatePaise ?? 0) : null]; };
 const marginText = (t: ProcessType) => { const b = rateBasis(store.company, t), [g, p] = margin(t); return [g !== null ? `${money(g)}${flatRate(b) ? '' : ' / g'}` : '', p !== null ? `${money(p)} / pc` : ''].filter(Boolean).join(' + '); };
 let addBasis = $derived(rateBasis(store.company, { templateId: draft.templateId || sameName(titleWords(draft.name)) }));
 let editBasis = $derived(rateBasis(store.company, { templateId: edit.templateId }));
</script>
<Card.Root>
 <Card.Header>
  <Card.Title class="flex items-center gap-2"><Tags class="size-5"/>Process types</Card.Title>
  <Card.Description>Reusable process catalogue: add these to any product. Link a type to the work template that does it: its type sets what the rates are per (a gram, a piece, both), a work on that template offers its processes first and takes the employee's rate.</Card.Description>
 </Card.Header>
 <Card.Content class="grid gap-4">
  {#if writable}<form class="grid gap-3 sm:grid-cols-2 lg:grid-cols-6 lg:items-end" onsubmit={add}>
   <label class="field"><span class="label">Process name</span><Input maxlength={60} placeholder="e.g. Gold Plating" bind:value={draft.name}/></label>
   <label class="field"><span class="label">Linked work template (optional)</span><select class="select" bind:value={draft.templateId}><option value="">{sameName(titleWords(draft.name)) ? 'Same name as the process' : 'None (a price for the step)'}</option>{#each store.company.workTemplates ?? [] as t (t.id)}<option value={t.id}>{t.name} · {workTypes[t.type]?.label ?? t.type}</option>{/each}</select></label>
   <div class="grid gap-3"><RateFields basis={addBasis} bind:gram={draft.price} bind:piece={draft.piece} who="Customer"/></div>
   <div class="grid gap-3"><RateFields basis={addBasis} bind:gram={draft.cost} bind:piece={draft.costPiece} who="Employee"/></div>
   <Button type="submit" disabled={busy}><Plus data-icon="inline-start"/>Add type</Button>
  </form>{/if}
  {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
  <!-- A table of the catalogue: each type's work template, usual rates and margin, and its steps on products by status. -->
  {#if types.length}<div class="overflow-x-auto rounded-lg border px-2"><table class="data-table w-full"><thead><tr>
   <th>Process type</th><th>Work template</th><th class="num">Customer rate</th><th class="num">Employee rate</th><th class="num">Margin</th><th class="num">Steps</th><th class="num">In process</th><th class="num">Done</th>{#if writable}<th class="no-print text-right">Actions</th>{/if}
  </tr></thead><tbody>
   {#each types as t (t.id)}{@const n = tally(t)}{@const tpl = processTemplate(store.company, t)}{@const b = rateBasis(store.company, t)}
    {#if editing === t.id}<tr class="bg-muted/30">
     <td><Input class="h-8 min-w-36" maxlength={60} aria-label="Process name" bind:value={edit.name}/>{#if n.all}<span class="label mt-1 block">Its {n.all} step{n.all === 1 ? '' : 's'} on products keep{n.all === 1 ? 's' : ''} {n.all === 1 ? 'its' : 'their'} own name and rates.</span>{/if}</td>
     <td><select class="select h-8 min-w-40" aria-label={`Work template of ${t.name}`} bind:value={edit.templateId}><option value="">None (a price for the step)</option>{#each store.company.workTemplates ?? [] as w (w.id)}<option value={w.id}>{w.name} · {workTypes[w.type]?.label ?? w.type}</option>{/each}</select></td>
     <td class="num"><RateFields basis={editBasis} bind:gram={edit.price} bind:piece={edit.piece} who={`Customer of ${t.name},`} compact/></td>
     <td class="num"><RateFields basis={editBasis} bind:gram={edit.cost} bind:piece={edit.costPiece} who={`Employee of ${t.name},`} compact/></td>
     <td class="num label">—</td><td class="num">{n.all}</td><td class="num">{n.running}</td><td class="num">{n.done}</td>
     <td class="no-print"><div class="flex justify-end gap-1"><Button size="sm" disabled={busy} onclick={keep}><Save data-icon="inline-start"/>Save</Button><Button size="sm" variant="ghost" onclick={() => { editing = ''; error = ''; }}>Cancel</Button></div></td>
    </tr>{:else}<tr>
     <td class="font-medium">{t.name}</td>
     <td>{#if tpl}{tpl.name}<div class="label">{workTypes[tpl.type]?.label ?? tpl.type}</div>{:else}<span class="label">None · a price for the step</span>{/if}</td>
     <td class="num whitespace-nowrap">{t.ratePaise || t.pieceRatePaise ? rateText(b, t.ratePaise, t.pieceRatePaise) : '—'}</td><td class="num whitespace-nowrap">{t.employeeRatePaise || t.employeePieceRatePaise ? rateText(b, t.employeeRatePaise, t.employeePieceRatePaise) : '—'}</td>
     <td class={['num whitespace-nowrap', margin(t).some(m => m !== null && m < 0) && 'text-red-700']}>{t.ratePaise || t.employeeRatePaise || t.pieceRatePaise || t.employeePieceRatePaise ? marginText(t) : '—'}</td>
     <td class="num">{n.all}</td><td class="num">{n.running}</td><td class="num">{n.done}</td>
     {#if writable}<td class="no-print"><div class="flex justify-end gap-0.5"><Button type="button" variant="ghost" size="icon-sm" aria-label={`Edit ${t.name}`} title="Edit" disabled={busy || !!editing} onclick={() => open(t)}><Pencil/></Button><Button type="button" variant="ghost" size="icon-sm" class="text-muted-foreground hover:text-destructive" aria-label={`Remove ${t.name}`} title={n.all ? `Products keep their ${n.all} step(s)` : 'Remove'} disabled={busy} onclick={() => remove(t)}><X/></Button></div></td>{/if}
    </tr>{/if}
   {/each}
  </tbody></table></div>
  {:else}<p class="label">No process types yet.</p>{/if}
 </Card.Content>
</Card.Root>
