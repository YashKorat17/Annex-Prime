<script lang="ts">
 import { ChevronDown, Layers, Plus, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import * as Collapsible from '$lib/components/ui/collapsible';
 import * as ContextMenu from '$lib/components/ui/context-menu';
 import { api, type Reply } from '$lib/api';
 import { percent, qtyLabel, suggestTouches, type ERPRecord, type RackItem, type Stock } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // v1.79: what a bill's picked product holds, shown as soon as it is picked: its whole stock, the line added last and the
 // heaviest line (Latest, Highest weight), then where it sits, rack group by rack group (each rack with its touches and
 // weights), and what sits on no rack. A click takes that touch, and that rack, for the line. Right-click (long-press on a
 // phone) a line for its menu: add it to the bill, or delete it from stock (stock that is gone: broken, lost, sent back).
 // onpick's rack: a rack's id, '' for stock on no rack, or none for Latest and Highest weight (the rack holding most of it).
 // Deleting a rack's line takes it off the rack and off the product's stock; deleting stock on no rack leaves the racks
 // as they are; deleting a whole touch empties every rack of it too, as the product page does.
 let { product, racks, imit, touch, rack, canStock, canRack, store, onpick }: { product: ERPRecord; racks: ERPRecord[]; imit: boolean; touch: number; rack: string; canStock: boolean; canRack: boolean; store?: WorkspaceStore; onpick: (s: Stock, rackId?: string) => void } = $props();
 const has = (x: { weightMg: number; pieces?: number }) => x.weightMg > 0 || (x.pieces ?? 0) > 0;
 // Unfinished stock (still being made) stays off bills, so it is not offered here either.
 let stocks = $derived(product.stocks.filter(s => !s.unfinished && has(s)));
 let picks = $derived(suggestTouches<Stock>(stocks));
 let total = $derived({ mg: stocks.reduce((t, s) => t + s.weightMg, 0), pcs: stocks.reduce((t, s) => t + (s.pieces ?? 0), 0) });
 // Every rack line of this product, then the racks grouped by their rack group (ungrouped racks last), each group and
 // each rack's lines heaviest first.
 let held = $derived(racks.filter(r => !r.is_delete).flatMap(r => r.rackItems.filter(i => i.productId === product.id && has(i)).map(line => ({ rack: r, line }))));
 let groups = $derived.by(() => {
  const m = new Map<string, Map<string, { rack: ERPRecord; lines: RackItem[] }>>();
  for (const h of held) { const g = m.get(h.rack.group || '') ?? new Map(); m.set(h.rack.group || '', g); const e = g.get(h.rack.id) ?? { rack: h.rack, lines: [] }; e.lines.push(h.line); g.set(h.rack.id, e); }
  return [...m.entries()].map(([name, g]) => { const list = [...g.values()].map(x => ({ ...x, lines: x.lines.sort((a, b) => b.weightMg - a.weightMg), mg: x.lines.reduce((t, l) => t + l.weightMg, 0) })).sort((a, b) => b.mg - a.mg);
   return { name, racks: list, mg: list.reduce((t, x) => t + x.mg, 0), pcs: list.reduce((t, x) => t + x.lines.reduce((s, l) => s + (l.pieces ?? 0), 0), 0) }; })
   .sort((a, b) => !a.name ? 1 : !b.name ? -1 : b.mg - a.mg);
 });
 // On no rack: each touch's stock less what the racks hold of it.
 let loose = $derived(stocks.map(s => { const on = held.filter(h => h.line.touchBps === s.touchBps); return { ...s, weightMg: s.weightMg - on.reduce((t, h) => t + h.line.weightMg, 0), pieces: (s.pieces ?? 0) - on.reduce((t, h) => t + (h.line.pieces ?? 0), 0) }; }).filter(has).sort((a, b) => b.weightMg - a.weightMg));
 // Long lists stay short until asked: the heaviest racks first.
 let all = $state(false);
 let rackCount = $derived(groups.reduce((t, g) => t + g.racks.length, 0));
 const shownRacks = (g: typeof groups[number], gi: number) => all ? g.racks : g.racks.slice(0, Math.max(0, 6 - groups.slice(0, gi).reduce((t, x) => t + x.racks.length, 0)));
 const at = (t: number) => imit || !t ? '' : ` at ${percent(t)}`;
 const label = (x: { touchBps: number; weightMg: number; pieces?: number }) => imit || !x.touchBps ? qtyLabel(x.weightMg, x.pieces ?? 0) : `${percent(x.touchBps)} · ${qtyLabel(x.weightMg, x.pieces ?? 0)}`;
 const tag = (s: Stock) => [s === picks.latest && 'Latest', s === picks.heaviest && 'Highest weight'].filter(Boolean).join(' · ');
 // v1.81: the racks and every touch fold away (closed at first, and as the user left it last time on this device), so a
 // bill shows only Latest, Highest weight and the touch the line took. The touch taken shows on its rack when it has one,
 // and only when it is neither Latest nor Highest weight (those chips light up for it already).
 const openKey = 'annexprime:line-stock-open';
 let open = $state((() => { try { return localStorage.getItem(openKey) === '1'; } catch { return false; } })());
 const setOpen = (v: boolean) => { open = v; try { localStorage.setItem(openKey, v ? '1' : '0'); } catch { /* private mode */ } };
 let taken = $derived.by(() => {
  if (!touch || touch === picks.latest?.touchBps || touch === picks.heaviest?.touchBps) return undefined;
  const h = rack ? held.find(x => x.rack.id === rack && x.line.touchBps === touch) : undefined;
  if (h) return { h, s: undefined };
  const s = stocks.find(x => x.touchBps === touch);
  return s ? { h: undefined, s } : undefined;
 });
 let busy = $state(false);
 // Through the store when there is one, so the lists (and this panel) show the stock as it is after.
 async function call(path: string, body: unknown) {
  busy = true;
  try { const r = store ? await store.after(api<Reply>(path, 'POST', body)) : await api<Reply>(path, 'POST', body); toast.success(r.message); }
  catch (e) { toast.error((e as Error).message); } finally { busy = false; }
 }
 function dropRackLine(r: ERPRecord, i: RackItem) {
  if (!confirm(`Delete ${qtyLabel(i.weightMg, i.pieces ?? 0)} of ${product.name}${at(i.touchBps)} from rack ${r.name} and from stock?`)) return;
  void call(`/records/racks/${r.id}/stock`, { productId: product.id, touchBps: i.touchBps, weightMg: i.weightMg, pieces: i.pieces ?? 0, remove: true });
 }
 function dropLoose(s: Stock) {
  if (!confirm(`Delete ${qtyLabel(s.weightMg, s.pieces ?? 0)} of ${product.name}${at(s.touchBps)} that is on no rack from stock? Racks keep what they hold.`)) return;
  void call(`/records/products/${product.id}/stock`, { delta: -s.weightMg, pieces: -(s.pieces ?? 0), touchBps: s.touchBps, reason: `Deleted from stock on a bill (on no rack)${at(s.touchBps)}` });
 }
 function dropTouch(t: number) {
  const s = stocks.find(x => x.touchBps === t); if (!s) return;
  if (!confirm(`Delete all ${qtyLabel(s.weightMg, s.pieces ?? 0)} of ${product.name}${at(t)} from stock? Racks holding it are emptied of it too.`)) return;
  void call(`/records/products/${product.id}/stock`, { delta: -s.weightMg, pieces: -(s.pieces ?? 0), touchBps: t, reason: `Deleted the stock${at(t)} on a bill` });
 }
</script>

{#snippet chip(x: { touchBps: number; weightMg: number; pieces?: number }, rackId: string | undefined, extra: string, remove: (() => void) | undefined, removeLabel: string)}
 <ContextMenu.Root>
  <ContextMenu.Trigger class="inline-block">
   <Button type="button" size="sm" variant={touch === x.touchBps && (rackId === undefined || rack === rackId) ? 'default' : 'outline'} class="h-auto py-1 tabular-nums" disabled={busy} title="Click to take it · right-click or long-press for more" onclick={() => onpick(x, rackId)}>{label(x)}{extra ? ` · ${extra}` : ''}</Button>
  </ContextMenu.Trigger>
  <ContextMenu.Content>
   <ContextMenu.Item onSelect={() => onpick(x, rackId)}><Plus/>Add to the bill</ContextMenu.Item>
   {#if remove || canStock}<ContextMenu.Separator/>{/if}
   {#if remove}<ContextMenu.Item variant="destructive" disabled={busy} onSelect={remove}><Trash2/>{removeLabel}</ContextMenu.Item>{/if}
   {#if canStock && stocks.some(s => s.touchBps === x.touchBps)}<ContextMenu.Item variant="destructive" disabled={busy} onSelect={() => dropTouch(x.touchBps)}><Trash2/>Delete all{at(x.touchBps)} from stock</ContextMenu.Item>{/if}
  </ContextMenu.Content>
 </ContextMenu.Root>
{/snippet}

{#if stocks.length}
<section class="rounded-md border p-2.5 text-sm" aria-label={`Stock of ${product.name}`}>
 <Collapsible.Root bind:open={() => open, setOpen} class="grid gap-2">
 <div class="flex flex-wrap items-center gap-1.5">
  <span class="font-medium">In stock <span class="tabular-nums">{qtyLabel(total.mg, total.pcs)}</span></span>
  {#if picks.latest}<span class="label">· Latest</span>{@render chip(picks.latest, undefined, tag(picks.latest).replace(/^Latest( · )?/, ''), undefined, '')}{/if}
  {#if picks.heaviest && picks.heaviest !== picks.latest}<span class="label">· Highest weight</span>{@render chip(picks.heaviest, undefined, '', undefined, '')}{/if}
  {#if !open && taken}<span class="label">· Taken</span>{#if taken.h}{const h = $derived(taken.h)}{@render chip(h.line, h.rack.id, h.rack.name, canRack ? () => dropRackLine(h.rack, h.line) : undefined, `Delete from rack ${h.rack.name} and stock`)}{:else if taken.s}{@render chip(taken.s, undefined, '', undefined, '')}{/if}{/if}
  <Collapsible.Trigger type="button" class="label ml-auto inline-flex cursor-pointer items-center gap-1 hover:text-foreground"><ChevronDown class="size-3.5 transition-transform {open ? 'rotate-180' : ''}"/>{open ? 'Show less' : rackCount ? `Racks and all purities (${rackCount} rack${rackCount === 1 ? '' : 's'})` : 'All purities'}</Collapsible.Trigger>
 </div>
 <Collapsible.Content class="grid gap-2">
 {#each groups as g, gi (g.name)}
  {const list = $derived(shownRacks(g, gi))}
  {#if list.length}
   <div class="grid gap-1">
    <div class="label flex items-center gap-1.5"><Layers class="size-3.5"/><span translate="no">{g.name || (groups.length > 1 ? 'Racks in no group' : 'Racks')}</span><span class="tabular-nums">· {g.racks.length} rack{g.racks.length === 1 ? '' : 's'} · {qtyLabel(g.mg, g.pcs)}</span></div>
    {#each list as x (x.rack.id)}
     <div class="flex flex-wrap items-center gap-1.5 pl-5">
      <span class="min-w-0 max-w-40 truncate font-medium" translate="no">{x.rack.name}</span>{#if x.rack.temp}<span class="rounded bg-amber-500/15 px-1.5 py-0.5 text-xs text-amber-700">temporary</span>{/if}{#if x.rack.box}<span class="rounded bg-muted px-1.5 py-0.5 text-xs">box</span>{/if}
      {#each x.lines as i (i.touchBps)}{@render chip(i, x.rack.id, '', canRack ? () => dropRackLine(x.rack, i) : undefined, `Delete from rack ${x.rack.name} and stock`)}{/each}
     </div>
    {/each}
   </div>
  {/if}
 {/each}
 {#if rackCount > 6}<Button type="button" variant="link" size="sm" class="h-auto justify-self-start p-0" onclick={() => all = !all}>{all ? 'Show fewer racks' : `Show all ${rackCount} racks`}</Button>{/if}
 {#if loose.length}
  <div class="grid gap-1">
   <span class="label">{held.length ? 'On no rack' : 'Stock by purity'}</span>
   <div class="flex flex-wrap items-center gap-1.5 {held.length ? 'pl-5' : ''}">{#each loose.slice(0, all ? loose.length : 8) as s (s.touchBps)}{@render chip(s, held.length ? '' : undefined, '', canStock && held.length ? () => dropLoose(s) : undefined, 'Delete what is on no rack from stock')}{/each}{#if !all && loose.length > 8}<Button type="button" variant="link" size="sm" class="h-auto p-0" onclick={() => all = true}>+{loose.length - 8} more</Button>{/if}</div>
  </div>
 {/if}
 </Collapsible.Content>
 </Collapsible.Root>
</section>
{/if}
