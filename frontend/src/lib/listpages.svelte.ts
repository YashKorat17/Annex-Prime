// The list pages read from the server a page of rows at a time (GET /api/page/{kind}, pages.rs), with what the page shows over the whole
// list: its total, its tabs' counts and, on Works and Retail invoices, their sums (works_page.rs, retail_page.rs). Records.svelte,
// WorksBoard.svelte and RetailPage.svelte ask through here.
import { untrack } from 'svelte';
import { api } from './api';
import type { FlowMonth } from './components/general/ExpenseMonths.svelte';
import { normalize, type ERPRecord, type Kind, type Metal, type ProcessStatus } from './types';

// ---------- what they answer ----------
// refills: every rack a temporary rack can refill, when they are asked for by name (the Racks page's groups).
export interface PageReply { data: ERPRecord[]; total: number; page: number; limit: number; counts: Record<string, number>; statuses: Record<string, number>; categories?: { name: string; count: number }[]; months?: FlowMonth[]; refills?: string[]; works?: WorksSide; retail?: RetailSide }

// How the Works page is looked at: a template's tab, an employee's, and its works one by one or grouped.
export interface WorksView { tab: string; who: string; view: 'records' | 'grouped' }
// What the Works page shows of all the works its search, filter and tabs leave. today is the server's day, which the due dates count from.
// template and employee: the tabs these works are of; employee is 'all' when the one asked for has none here. tabs: how many works are on
// each template's tab, only those with some. unfinished: the first of them, and how many there are.
export interface WorksSide { today: string; template: string; employee: string; tabs: Record<string, number>; people: { id: string; name: string | null; open: number; count: number }[]; open: number; amountPaise: number; unfinished: { rows: ERPRecord[]; total: number; late: number; pending: number }; groups?: WorkGroup[]; sum?: WorkSum; listed?: number }
// billedPaise: what customers pay for the works that have a profit; earnedPaise: what those works cost.
export interface WorkSum { weightMg: number; pieces: number; amountPaise: number; billedPaise: number; earnedPaise: number }
// What a work is for: the product and the step it is linked to, as far as the role opens them; what the step's customer pays for it (null
// for a work without a profit); and, while it is unfinished, when it should be back (workdue.rs).
export interface WorkJob { product?: { id: string; name: string; code: string }; step?: { code: string; name: string; status: ProcessStatus; customerId: string; customer: string; here: boolean }; billedPaise?: number | null; due?: { days: number; dueDate: string; late: number; learned: number; pace: number } }
// The works one employee does on one product for one customer. loose: how many of them can be ticked; templateId and processId: what its
// next work starts with.
export interface WorkGroup { key: string; product?: { id: string; name: string; code: string }; customerId: string; customer: string; employeeId: string; employee: string | null; count: number; loose: number; running: number; done: number; first: string; last: string; templateId: string; processId: string; sum: WorkSum }
/** The group a work belongs to, as the server names it (works_page.rs, group_key). */
export const workGroup = (r: ERPRecord) => `${r.job?.product?.id ?? ''}|${r.job?.step?.customerId ?? ''}|${r.customerId}`;

// The Retail invoices page: listed is what all the bills of the tab come to, period the bills of the dates picked, received the payments
// taken in them, owed what is still owed on any date. bills: how many there are at all. trend: the days or months with bills.
interface RetailSide {
 bills: number; buyers: number; listed: { amountPaise: number; paidPaise: number; duePaise: number }; period: { count: number; salesPaise: number; discountPaise: number; weightMg: number };
 received: { paise: number; count: number; backPaise: number; methods: { method: string; paise: number }[] }; owed: { duePaise: number; count: number };
 top: { name: string; weightMg: number; paise: number; bills: number }[]; trend: { first: string; last: string; monthly: boolean; sums: [string, number, number][] } | null;
}

// ---------- asking ----------
// The server pages last read, by list and request: a list opened again (Back, or its link) shows at once from here, and
// is asked for again only when a record has changed since or it is over 30 seconds old.
// They are one person's in one company (who): the next one to sign in on this tab starts with none of them.
const pageCache = new Map<string, { at: number; records: unknown; reply: unknown }>();
let cachedFor = '';
const cacheFor = (who: string) => { if (who !== cachedFor) { cachedFor = who; pageCache.clear(); onWay.clear(); } return pageCache; };
// The pages on their way, by the same key, with the records they were asked beside: a list opened while its page was asked for ahead
// waits for that answer instead of asking twice.
const onWay = new Map<string, { records: unknown; reply: Promise<unknown> }>();
const rows = (list: ERPRecord[]) => list.map(normalize);
/** A page's rows in their full shape. */
const asRows = (r: PageReply): PageReply => ({ ...r, data: rows(r.data), ...(r.works ? { works: { ...r.works, unfinished: { ...r.works.unfinished, rows: rows(r.works.unfinished.rows) } } } : {}) });
/** Asks for a page: key is what follows /page/, and records what the app holds, a new list after every save and live update. */
export function askPage<T = PageReply>(key: string, records: unknown, read: (raw: T) => T = asRows as unknown as (raw: T) => T): Promise<T> {
 const on = onWay.get(key);
 if (on && on.records === records) return on.reply as Promise<T>;
 const reply = api<T>(`/page/${key}`).then(read).finally(() => { if (onWay.get(key)?.reply === reply) onWay.delete(key); });
 onWay.set(key, { records, reply });
 return reply;
}
const keep = (key: string, records: unknown, reply: unknown) => { pageCache.set(key, { at: Date.now(), records, reply }); if (pageCache.size > 40) pageCache.delete(pageCache.keys().next().value!); };
const fresh = (key: string, records: unknown) => { const hit = pageCache.get(key); return !!hit && hit.records === records && Date.now() - hit.at < 30_000; };

/** What a page draws of the server's answer: the one held for its request at once, and the new one when it comes. What was drawn stays
 * meanwhile, so nothing jumps while a search is typed. */
export class Answer<T extends object = PageReply> {
 reply = $state.raw<T | null>(null);
 // The request the reply is of: another one than was asked for last while that is on its way.
 drawn = $state('');
 error = $state('');
 #turn = 0;
 // The request asked for last, and the turn whose answer came last. An answer is drawn though the same request was asked again since:
 // where colleagues save faster than the server answers, the list would never move otherwise. One that comes after a newer one, is of
 // another request, or of the company this tab worked in before, is not.
 #asked = '';
 #shown = 0;
 #read?: (raw: T) => T;
 constructor(read?: (raw: T) => T) { this.#read = read; }
 /** The answer held for a request, drawn with the page's first paint. */
 held(who: string, key: string) { const hit = cacheFor(who).get(key); if (hit) { this.reply = hit.reply as T; this.drawn = key; } }
 /** Asks, from an effect that reads the request and records: again when either changes. wait: how long typing may go on first.
  * came hears of each answer as it is drawn. Returns what the effect cleans up. */
 ask(who: string, key: string, records: unknown, wait = 0, came?: (reply: T) => void) {
  const hit = cacheFor(who).get(key), turn = ++this.#turn;
  this.#asked = key;
  const draw = (reply: T) => { this.reply = reply; this.drawn = key; this.error = ''; came?.(reply); };
  if (hit) { untrack(() => draw(hit.reply as T)); if (fresh(key, records)) return; }
  const timer = setTimeout(() => askPage<T>(key, records, this.#read).then(r => { if (cachedFor === who && key === this.#asked && turn > this.#shown) { this.#shown = turn; keep(key, records, r); draw(r); } }).catch(e => { if (turn === this.#turn) this.error = (e as Error).message; }), wait);
  return () => clearTimeout(timer);
 }
}

/** Asks for a page that is most likely wanted next, unless it is held. */
export function pageAhead(who: string, key: string, records: unknown) {
 cacheFor(who);
 if (!fresh(key, records)) askPage(key, records).then(r => { if (cachedFor === who) keep(key, records, r); }).catch(() => { /* asked again when it is opened, which says why */ });
}
// What each list is asked for when it is opened afresh, in the words and the order of its page's own request.
const opening: Partial<Record<Kind, Record<string, string>>> = {
 invoices: { stage: 'all' }, orders: { side: 'received', progress: 'unfinished' }, products: { category: 'all' }, customers: { sort: 'fine' }, payments: {},
 racks: { refills: '1' }, employees: {}, wages: {}, works: { template: 'all', employee: 'all', view: 'records' }, retail: { limit: '50', paid: 'unpaid', sort: 'new' },
};
/** The first page of a list, as it is asked for when it is opened with nothing searched for or picked. */
export const firstPage = (kind: Kind, metal: Metal, own: Record<string, string> = {}) => `${kind}?${new URLSearchParams({ metal, page: '1', limit: '15', filter: 'all', ...opening[kind], ...own })}`;
/** Asks for the first page of a list that is about to be opened (ahead.ts). */
export function listAhead(kind: Kind, metal: Metal, who: string, records: unknown) { if (opening[kind]) pageAhead(who, firstPage(kind, metal), records); }

/** Every row a request finds, however many pages of 5,000 that takes: for an export, labels, or a change of all that is listed. */
export async function everyRow(kind: Kind, asked: URLSearchParams): Promise<ERPRecord[]> {
 const all = new Map<string, ERPRecord>(), query = new URLSearchParams(asked);
 for (let page = 1; ; page++) {
  query.set('all', '1'); query.set('page', String(page));
  const r = await api<PageReply>(`/page/${kind}?${query}`);
  for (const x of r.data) all.set(x.id, normalize(x));
  if (page * r.limit >= r.total) return [...all.values()];
 }
}
