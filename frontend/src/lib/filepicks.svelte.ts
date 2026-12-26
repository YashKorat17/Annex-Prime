import { toast } from 'svelte-sonner';
import { api } from './api';
import { carryTiles } from './dropfiles';
import type { StorageItem } from './storage';
// Ticking several files and folders of a page (Storage, the CAD Designer) and dragging them into a folder, as in a computer's own
// folders. A mouse ticks without pressing anything first: by the box that shows on a tile, or with Ctrl or Shift and a click. What is
// ticked is dragged together, and goes into the folder it is let go on at once, with nothing more to press.
const most = 500;
export const many = (n: number, one = 'item') => `${n} ${n === 1 ? one : `${one}s`}`;
export class FilePicks {
 /** Select was pressed: a plain click ticks too, which is how a finger does it. */
 mode = $state(false);
 picked = $state.raw<Map<string, StorageItem>>(new Map());
 on = $derived(this.mode || this.picked.size > 0);
 chosen = $derived([...this.picked.values()]);
 /** What is being dragged on the page: the tile taken hold of, or all that is ticked when it is one of those. */
 dragged = $state.raw<StorageItem[]>([]);
 /** The folder something is held over now, whether tiles of the page or files from the computer; its ID is '' for Storage's Home. */
 over = $state.raw<{ id: string; name: string } | null>(null);
 /** Requests for several are on their way. */
 busy = $state(false);
 private last = '';
 private order: () => StorageItem[];
 private open: (item: StorageItem) => void;
 private changed: () => Promise<void>;
 /** order: the tiles as they are seen, for a range of them; open: what a plain click does; changed reads the list again. */
 constructor(order: () => StorageItem[], open: (item: StorageItem) => void, changed: () => Promise<void>) { this.order = order; this.open = open; this.changed = changed; }

 pick(item: StorageItem) {
  const m = new Map(this.picked);
  if (!m.delete(item.id)) { if (m.size >= most) { toast.error(`Choose up to ${most} at a time`); return; } m.set(item.id, item); }
  this.picked = m; this.last = item.id;
 }
 /** A click on a tile: it opens, or is ticked while ticking. With Ctrl (⌘) it is ticked at any time, with Shift every tile from the last
  * one ticked. A folder still opens by a plain click, so one can go on ticking inside it. */
 tap(e: MouseEvent, item: StorageItem) {
  const add = e.ctrlKey || e.metaKey, order = this.order(), at = order.findIndex(i => i.id === item.id), from = e.shiftKey ? order.findIndex(i => i.id === this.last) : -1;
  if (!add && !e.shiftKey && (!this.on || item.type === 'folder')) { this.open(item); return; }
  if (from < 0) { this.pick(item); return; }
  const m = new Map(this.picked);
  for (const i of order.slice(Math.min(from, at), Math.max(from, at) + 1)) if (m.size < most) m.set(i.id, i);
  this.picked = m; this.last = item.id;
 }
 all(items: StorageItem[], tick: boolean) { const m = new Map(this.picked); for (const i of items) { if (!tick) m.delete(i.id); else if (m.size < most) m.set(i.id, i); } this.picked = m; }
 stop() { this.mode = false; this.picked = new Map(); this.last = ''; }
 /** What is ticked goes on with what the server says of it now. */
 refresh(items: StorageItem[]) { if (!this.picked.size) return; const m = new Map(this.picked); for (const i of items) if (m.has(i.id)) m.set(i.id, i); this.picked = m; }

 // ----- several requests -----
 /** One request for each, four at a time: one that is refused says why, and the rest go on. What came through is ticked no more. When
  * deleting, what is gone already (a file in a folder deleted with it) counts as done. */
 async each(list: StorageItem[], call: (i: StorageItem) => Promise<unknown>, did: (n: number) => string, o: { deletes?: boolean; keep?: boolean } = {}) {
  this.busy = true;
  let why = ''; const left = [...list], done = new Set<string>();
  await Promise.all(Array.from({ length: 4 }, async () => {
   for (let i = left.shift(); i; i = left.shift()) {
    try { await call(i); done.add(i.id); } catch (e) { if (o.deletes && (e as { status?: number }).status === 404) done.add(i.id); else why = (e as Error).message; }
   }
  }));
  this.busy = false;
  if (done.size) toast.success(did(done.size));
  if (why) toast.error(`${list.length - done.size} of ${list.length} could not: ${why}`);
  if (!o.keep) this.picked = new Map([...this.picked].filter(([id]) => !done.has(id)));
  await this.changed();
 }
 remove(list: StorageItem[]) { return this.each(list, i => api(`/storage/${i.id}`, 'DELETE'), n => `${many(n)} deleted`, { deletes: true }); }

 // ----- dragging -----
 /** A tile is taken hold of. A finger drags the page itself, so on a phone "Move to a folder" does the moving. */
 lift(e: DragEvent, item: StorageItem) {
  this.dragged = this.picked.has(item.id) ? this.chosen.filter(i => i.canChange && !i.cad) : [item];
  carryTiles(e, this.dragged.length > 1 ? many(this.dragged.length) : item.name);
 }
 drop() { this.dragged = []; this.over = null; }
 /** Whether what is dragged can go into this folder: not into itself, nor to where all of it is already. */
 lands(to: string, mayAdd: boolean) { return mayAdd && !this.dragged.some(i => i.id === to) && this.dragged.some(i => (i.parentId ?? '') !== to); }
 /** For a folder something may be held over: it is the one named in the hint (DropHint.svelte) until that leaves it. */
 hold(id: string, name: string) { return (on: boolean) => { if (on) { if (this.over?.id !== id) this.over = { id, name }; } else if (this.over?.id === id) this.over = null; }; }
 async move(list: StorageItem[], to: string, name = '') {
  this.drop();
  const going = list.filter(i => i.canChange && !i.cad && i.id !== to && (i.parentId ?? '') !== to);
  if (!going.length || this.busy) return;
  await this.each(going, i => api(`/storage/${i.id}`, 'PATCH', { parentId: to }), n => name ? `${many(n)} moved to ${name}` : `${many(n)} moved`);
 }
}
