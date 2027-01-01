import { tick } from 'svelte';
import { listChanges, listCursor, listNext, listPage, listSize, productStock, racksLean, rackWhole, recordsByIds, searchRecords } from './api';
import { findLabel, readLabelCode } from './scan';
import { inMetal, type ERPRecord, type Metal } from './types';
import type { WorkspaceStore } from './workspace.svelte';
// What a bill's form, a payment's, a work's and an order's conversion read of customers, products and racks (v2.21). The page opens before
// any of the three is in memory. A short list then loads whole behind the open page (store.need) and the store keeps it current,
// so from there on everything works from memory. A long one is never downloaded: what is searched for, picked, scanned or on the
// bill already is asked for by itself, kept here while the page is open, and kept current as the store keeps its whole lists: by asking
// what was saved since (again).
// Whichever way a list is read, what needs a record waits for it here first (stock, fetch, contents, label), and then finds it in
// customers, products and racks. These hold whole records only: a row cut to what some page shows would save a line wrong.
export type Listed = 'customers' | 'products' | 'racks';
// The longest list that loads whole. A thousand products or customers are one answer of some 60 KB, a hundred racks with all
// their stock lines about as much.
const most: Record<Listed, number> = { customers: 1000, products: 1000, racks: 100 };
// With more products than this to read at once, the racks load whole instead of one question a product.
const each = 8;
// As many as a picker shows at once (Combobox).
const shown = 50;
// Between two rounds of catching up (again), in milliseconds.
const pause = 2000;
// The lists found to be long, so the next form in this tab does not ask how long they are.
const long = new Set<string>();
const gone404 = (e: unknown) => (e as { status?: number }).status === 404;

export class BillLists {
 private store: WorkspaceStore;
 private metal: Metal;
 private kinds: readonly Listed[];
 // Whole customers and products asked for by themselves, the racks without their stock lines, and by product the racks that hold it, each
 // cut to its lines of that product.
 private rows = $state.raw<ReadonlyMap<string, ERPRecord>>(new Map());
 private lean = $state.raw<ERPRecord[]>([]);
 private placed = $state.raw<ReadonlyMap<string, ERPRecord[]>>(new Map());
 // What was saved since the page opened, of every list read by parts: whole, or undefined where it is gone. It goes before all of the
 // above, which was read earlier, or may still be on its way from before the change. A rack read with everything on it (contents) is
 // kept here too, as the others have the lines of some products only.
 private now = $state.raw<ReadonlyMap<string, ERPRecord | undefined>>(new Map());
 private begun = $state.raw<ReadonlySet<Listed>>(new Set());
 // Products and racks in memory when the page opened, from pages read before it: their stock may be old, so they are not taken from
 // there. One that comes later was made just now.
 private before: ReadonlySet<string>;
 // Each list is settled once it is whole in memory, or known to be read by parts. Nothing is read before start, which the first question
 // for a list calls (ready); a form that needs them from the beginning calls it at once.
 private settled: Record<Listed, Promise<void>>;
 private start: () => void = () => {};
 private started = false;
 // Where the changes not read yet start, by the server's clock (start). 0: unknown.
 private since: Promise<number>;
 private asked = new Map<string, Promise<void>>();

 /** later: the lists are read when the form first asks for something of them, and not with the page (a work: most name no product). */
 constructor(store: WorkspaceStore, metal: Metal, kinds: readonly Listed[] = ['customers', 'products', 'racks'], later = false) {
  this.store = store; this.metal = metal; this.kinds = kinds;
  this.before = new Set(store.records.filter(r => r.kind === 'products' || r.kind === 'racks').map(r => r.id));
  const begin = new Promise<void>(go => { this.start = () => { this.started = true; go(); }; });
  this.since = begin.then(() => { const part = kinds.find(k => !store.has([k])); return part ? this.cursor(part) : 0; });
  const settle = (k: Listed) => kinds.includes(k) ? begin.then(() => this.settle(k)) : Promise.resolve();
  this.settled = { customers: settle('customers'), products: settle('products'), racks: settle('racks') };
  if (!later) this.start();
 }
 // The server's cursor lies half a minute back, so one asked for within twenty seconds of the first records leaves nothing out either.
 private async cursor(kind: Listed) {
  for (const until = Date.now() + 20000; Date.now() < until;) {
   const at = await listCursor(kind).catch(() => 0);
   if (at) return at;
   await new Promise(r => setTimeout(r, pause));
  }
  return 0;
 }
 private async settle(kind: Listed) {
  const { store } = this, key = `${store.company.id}/${kind}`;
  if (store.has([kind])) return;
  try {
   if (kind === 'racks') {
    this.lean = await racksLean();
    // A box sells everything in it, so a business with boxes needs what its racks hold however many they are.
    if (this.lean.length > most.racks && !this.lean.some(r => r.box)) return;
   } else {
    if (long.has(key)) return;
    if (await listSize(kind) > most[kind]) { long.add(key); return; }
   }
   await store.need([kind]);
  } catch { /* read by parts then, and what is asked for next says what is wrong */ }
 }

 /** Whether the list is in memory whole (or this person may not read it, and it stays empty). */
 whole(kind: Listed) { return this.store.has([kind]); }
 /** Answers once the list is in memory whole, or known to be read by parts. */
 ready(kind: Listed) { if (!this.started) this.start(); return this.settled[kind]; }
 /** Whether a picker of this list has nothing to show yet only because its first records are still on their way. */
 waiting(kind: Listed) { return !this.whole(kind) && !this.begun.has(kind); }

 customers = $derived.by(() => this.of('customers'));
 products = $derived.by(() => this.of('products'));
 private of(kind: 'customers' | 'products') {
  const held = this.store.records.filter(r => r.kind === kind);
  if (this.whole(kind)) return held;
  const all = new Map(held.filter(r => !this.before.has(r.id)).map(r => [r.id, r]));
  for (const r of this.rows.values()) if (r.kind === kind) all.set(r.id, r);
  return this.newest(kind, all);
 }
 // What was saved since goes over what was read before it; one not read before goes first, as a new one does in a whole list.
 private newest(kind: Listed, all: Map<string, ERPRecord>) {
  const more: ERPRecord[] = [];
  for (const [id, r] of this.now) if (!r) all.delete(id); else if (r.kind === kind) { if (all.has(id)) all.set(id, r); else more.push(r); }
  return [...more, ...all.values()];
 }
 // Racks read by parts hold the lines of the products asked for (stock), and one saved since the page opened all of its own.
 racks = $derived.by(() => {
  const held = this.store.records.filter(r => r.kind === 'racks');
  if (this.whole('racks')) return held;
  const all = new Map([...this.lean, ...held.filter(r => !this.before.has(r.id))].map(r => [r.id, { ...r, rackItems: [] } as ERPRecord]));
  for (const racks of this.placed.values()) for (const r of racks) {
   const at = all.get(r.id);
   if (at) at.rackItems.push(...r.rackItems); else all.set(r.id, { ...r, rackItems: [...r.rackItems] });
  }
  return this.newest('racks', all);
 });

 /** Whether these products are in memory (with the racks that hold them, where the form reads racks), so a line can be made, or checked,
  * at once. */
 knows(ids: readonly string[]) {
  const row = (id: string) => this.whole('products') || this.rows.has(id) || this.now.has(id), racks = (id: string) => !this.kinds.includes('racks') || this.whole('racks') || this.placed.has(id);
  return ids.every(id => !id || this.gone(id) || row(id) && racks(id));
 }
 private gone(id: string) { return this.now.has(id) && !this.now.get(id); }
 /** Brings products with the racks that hold them: when one is picked, and before a bill is checked against the stock. */
 async stock(ids: readonly string[]) {
  const want = [...new Set(ids)].filter(Boolean);
  if (!want.length) return;
  await Promise.all([this.ready('products'), this.ready('racks')]);
  if (!this.whole('racks')) {
   const miss = want.filter(id => !this.placed.has(id) && !this.gone(id));
   if (miss.length <= each) await Promise.all(miss.map(id => this.place(id)));
   else await this.store.need(['racks']);
  }
  await this.fetch('products', want);
 }
 /** Brings customers or products whole. One that is gone is found in no list afterwards. */
 async fetch(kind: 'customers' | 'products', ids: readonly string[]) {
  await this.ready(kind);
  if (this.whole(kind)) return;
  const miss = [...new Set(ids)].filter(id => id && !this.rows.has(id) && !this.now.has(id));
  for (let i = 0; i < miss.length; i += 200) {
   const part = miss.slice(i, i + 200), rows = await recordsByIds(kind, part), got = new Set(rows.map(r => r.id));
   this.keep(rows);
   this.lose(part.filter(id => !got.has(id)));
  }
 }
 /** A rack with everything on it, its products in memory: a box going onto a bill, or a rack whose lines are to be picked from. */
 async contents(id: string): Promise<ERPRecord | undefined> {
  await this.ready('racks');
  // A form that reads no racks does not follow what changes on them either, so it reads the rack anew each time.
  if (!this.whole('racks') && (!this.now.get(id) || !this.kinds.includes('racks'))) {
   const read = await rackWhole(id).catch(e => { if (gone404(e)) return undefined; throw e; });
   this.now = new Map(this.now).set(id, read);
  }
  const rack = this.racks.find(r => r.id === id);
  if (rack) await this.fetch('products', rack.rackItems.map(i => i.productId));
  return rack;
 }
 /** The product or rack a scanned or typed code is, and what its label says; nothing when none has it. Racks are all in memory by
  * name and code, so only a product is asked for. A form that reads no racks (a work's) brings their names and codes once something is
  * scanned that is no product. */
 async label(code: string) {
  await Promise.all([this.ready('products'), this.ready('racks')]);
  const here = findLabel(code, [...this.products, ...this.racks]) ?? (this.whole('products') ? undefined : await this.product(code));
  if (here || this.kinds.includes('racks') || this.whole('racks')) return here;
  this.lean = await racksLean();
  return findLabel(code, this.racks);
 }
 private async product(code: string) {
  const old = /^annexprime:v1:[^:]+:(.+)$/.exec(code)?.[1];
  if (old) await this.fetch('products', [old]);
  // One answer is enough: the server puts the product whose code or QR it is first.
  else this.keep((await Promise.all([...new Set([code, readLabelCode(code).base])].filter(c => c.length <= 100).map(c => searchRecords(c, 'products', 1)))).flat());
  return findLabel(code, this.products);
 }
 /** What a picker finds on the server for what is typed: IDs, closest first, the records themselves being in memory by then. fits: the
  * ones the picker offers (customers, or suppliers), so enough of them are found among the others. purity: the picker offers each purity
  * a product holds too, so a word may be one ("chain 91.6"). */
 async find(kind: 'customers' | 'products', q: string, fits?: (r: ERPRecord) => boolean, purity = false): Promise<string[]> {
  await this.ready(kind);
  // Every record is in memory: the picker finds the names itself, and the server the misspelt ones.
  if (this.whole(kind)) return (await searchRecords(q, kind)).map(r => r.id);
  const near = async () => { const rows = await searchRecords(q, kind, 60); this.keep(rows); return rows.map(r => r.id); };
  const answers = await Promise.allSettled([near(), this.listed(kind, q, fits, purity)]);
  if (answers.every(a => a.status === 'rejected')) throw (answers[0] as PromiseRejectedResult).reason;
  return [...new Set(answers.flatMap(a => a.status === 'fulfilled' ? a.value : []))];
 }
 // The search above looks through every metal and stops at 60, the misspelt names among them. The list page's own search adds the
 // matches of this metal, a page at a time until there are as many as a picker shows.
 private async listed(kind: 'customers' | 'products', q: string, fits: (r: ERPRecord) => boolean = () => true, purity = false) {
  const ids: string[] = [];
  for (let page = 1; page <= 5 && ids.length < shown; page++) {
   const { rows, total } = await listPage(kind, { metal: this.metal, q, page: String(page), limit: '100', ...(purity ? { purity: '1' } : {}) });
   ids.push(...rows.filter(fits).map(r => r.id));
   if (page * 100 >= total) break;
  }
  const found = ids.slice(0, shown);
  await this.fetch(kind, found);
  return found;
 }
 /** Brings what a picker shows before anything is typed: the newest of the list, of those the picker offers. */
 async begin(kind: 'customers' | 'products', fits?: (r: ERPRecord) => boolean) {
  // Asked for again for the other side (suppliers after customers): the picker waits for those now.
  if (this.begun.has(kind)) this.begun = new Set([...this.begun].filter(k => k !== kind));
  await this.ready(kind);
  if (!this.whole(kind)) await this.first(kind, fits).catch(() => { /* typing asks for them */ });
  this.begun = new Set([...this.begun, kind]);
 }
 private async first(kind: 'customers' | 'products', fits: (r: ERPRecord) => boolean = () => true) {
  let found = 0, after = '';
  for (let page = 1; page <= 5 && found < shown; page++) {
   const { rows, next } = await listNext(kind, after);
   this.keep(rows);
   found += rows.filter(r => inMetal(r, this.metal) && fits(r)).length;
   if (!next) break;
   after = next;
  }
 }
 /** After every catch-up of the store, which keeps only whole lists current: what was saved since in the lists read by parts. One round at
  * a time: changes that come during one are covered by one more after a pause, so the many saves of a busy shop do not bring as many
  * requests. One that fails is tried twice more, as the store does not tell of the same change again. */
 again(): Promise<void> {
  if (this.round) { this.more = true; return this.round; }
  const run = async () => {
   let failed: boolean, tries = 3;
   do {
    this.more = failed = false;
    try { await this.catchUp(); } catch (e) { if (!--tries) throw e; failed = true; }
    if (failed || this.more && !this.soon) await new Promise<void>(r => { this.wake = r; setTimeout(r, pause); });
    this.soon = false;
   } while (failed || this.more);
  };
  return this.round = run().finally(() => { this.round = null; this.more = this.soon = false; });
 }
 private round: Promise<void> | null = null;
 private more = false;
 private soon = false;
 private wake: (() => void) | undefined;
 /** Answers once what was changed from the page itself is here (stock added to a short line), before it can be changed again. The
  * person waits for this one, so it does not wait out a pause. */
 async current() {
  await tick();
  if (!this.round) return;
  this.soon = true; this.wake?.();
  await this.round.catch(() => { /* the API checks the stock itself when the bill is saved */ });
 }
 private async catchUp() {
  const parts = this.kinds.filter(k => !this.whole(k));
  if (!parts.length || !this.started) return;
  const since = await this.since;
  // With no place to start from, or more changed than one answer holds (a restore), a list loads whole, as the store's own do.
  if (!since) return this.store.need(parts);
  const got = await Promise.all(parts.map(k => listChanges(k, since))), now = new Map(this.now);
  for (const { rows, gone } of got) { for (const r of rows) now.set(r.id, r); for (const id of gone) now.set(id, undefined); }
  this.now = now;
  this.since = Promise.resolve(Math.min(...got.map(g => g.cursor)));
  const full = got.filter(g => g.full).map(g => g.kind);
  if (full.length) await this.store.need(full);
 }

 // One product with its racks. Two that ask for it at once share the answer.
 private place(id: string): Promise<void> {
  const same = this.asked.get(id);
  if (same) return same;
  const put = (racks: ERPRecord[]) => { this.placed = new Map(this.placed).set(id, racks); };
  const run = productStock(id).then(({ product, racks }) => { this.keep([product]); put(racks); })
   .catch(e => { if (!gone404(e)) throw e; this.lose([id]); put([]); }).finally(() => this.asked.delete(id));
  this.asked.set(id, run);
  return run;
 }
 private keep(rows: ERPRecord[]) { if (rows.length) this.rows = new Map([...this.rows, ...rows.map(r => [r.id, r] as const)]); }
 // Asked for and not there. One saved since the page opened is there all the same: that answer was older than the save.
 private lose(ids: string[]) { const miss = ids.filter(id => !this.now.has(id)); if (miss.length) this.now = new Map([...this.now, ...miss.map(id => [id, undefined] as const)]); }
}
