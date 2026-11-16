import type { PurityShare, ReorderItem, ReorderPlan } from './ai';
import { isShort, lowStock, priorityOf, rangeTree, inRange, type Company, type ERPRecord, type Metal, type Priority, type RangeView, type Stock, type TouchRange } from './types';
// Products → Low stock: every product at its minimum or less, in its range group (group by group, as the groups nest) or on its
// own minimum; what is already on order for it; its priority from AnnexOne AI's demand forecast; and what to order.

// A line of an open purchase order (open, in progress or ready, not yet made into a purchase invoice): stock already on its way.
// Once the order is filled (made into a purchase invoice, or completed) or cancelled, its lines leave this list and the tag goes.
// touchBps up to touchToBps: the touches asked for (touchToBps 0: touchBps exactly). lowFor: the low stock rows it was ordered for
// (range group ids, 'own'); empty for a line made in the order form.
export interface OrderedLine { orderId: string; code: string; party: string; date: string; dueDate: string; touchBps: number; touchToBps: number; weightMg: number; status: string; lowFor: string[] }
const openPurchase = (r: ERPRecord) => r.kind === 'orders' && r.type === 'purchase' && !r.convertedId && ['open', 'in_progress', 'ready'].includes(r.status);
export function orderedLines(records: ERPRecord[], metal: Metal) {
 const out = new Map<string, OrderedLine[]>();
 for (const o of records) {
  if (!openPurchase(o) || o.metal !== metal) continue;
  for (const l of o.lines) if (l.productId) out.set(l.productId, [...(out.get(l.productId) ?? []), { orderId: o.id, code: o.code, party: o.customerName, date: o.date, dueDate: o.dueDate, touchBps: l.stockTouchBps || l.touchBps, touchToBps: l.stockTouchBps ? 0 : l.touchToBps ?? 0, weightMg: l.netWeightMg || l.weightMg, status: o.status, lowFor: l.lowFor ?? [] }]);
 }
 return out;
}

// Which low stock row an order line was made for: the range group's id, or 'own' for the product's own minimum.
export const lowPlace = (view: RangeView | null) => view?.group.id ?? 'own';
// Whether an open order line counts for a row. One ordered from the low stock tab counts only for the rows it was ordered for, so a
// product low in two groups and ordered for one shows Ordered in that one alone; one made in the order form counts wherever the
// touches it asks for meet the row's range.
export const orderedFor = (l: OrderedLine, place: string, range: TouchRange | null) => l.lowFor.length ? l.lowFor.includes(place) : !range || (l.touchBps <= range.maxTouchBps && (l.touchToBps || l.touchBps) >= range.minTouchBps);

// One low row: a product low in a group (view; range: the touches the group counts, null for every touch) or at its own minimum
// or less (view null, every touch). ordered: open purchase order lines of it for this row (orderedFor).
export interface LowRow { key: string; product: ERPRecord; view: RangeView | null; range: TouchRange | null; stocks: Stock[]; held: number; min: number; ordered: OrderedLine[]; orderedMg: number }
// A group holding low products, in it or in a group inside it; count: low rows in it and inside it.
export interface LowGroup { view: RangeView; rows: LowRow[]; kids: LowGroup[]; count: number }
export interface LowTree { groups: LowGroup[]; own: LowRow[]; all: LowRow[] }
export function lowTree(c: Company, records: ERPRecord[], metal: Metal): LowTree {
 const orders = orderedLines(records, metal);
 const row = (key: string, product: ERPRecord, view: RangeView | null, range: TouchRange | null, stocks: Stock[], held: number, min: number): LowRow => {
  const ordered = (orders.get(product.id) ?? []).filter(l => orderedFor(l, lowPlace(view), range));
  return { key, product, view, range, stocks, held, min, ordered, orderedMg: ordered.reduce((sum, l) => sum + l.weightMg, 0) };
 };
 const walk = (v: RangeView): LowGroup | null => {
  const kids = (v?.kids ?? []).map(walk).filter((g): g is LowGroup => !!g);
  const rows = (v?.members ?? []).filter(isShort).map(m => row(`${v.group.id}:${m.product.id}`, m.product, v, v.range, m.stocks ?? [], m.held, m.min));
  const count = rows.length + kids.reduce((sum, k) => sum + k.count, 0);
  return count ? { view: v, rows, kids, count } : null;
 };
 const groups = rangeTree(c, records ?? [], metal).map(walk).filter((g): g is LowGroup => !!g);
 const own = lowStock((records ?? []).filter(r => r && r.kind === 'products' && r.metal === metal)).map(r => row(`own:${r.product.id}`, r.product, null, null, r.product.stocks ?? [], r.held, r.min));
 const flat = (list: LowGroup[]): LowRow[] => (list ?? []).flatMap(g => [...(g?.rows ?? []), ...flat(g?.kids ?? [])]);
 return { groups, own, all: [...flat(groups), ...own] };
}

// The share of a product's sales at the touches a row counts (1 for every touch, or when nothing has sold yet).
export const rangeShare = (mix: PurityShare[] | null | undefined, range: TouchRange | null) => !range || !mix?.length ? 1 : mix.filter(m => inRange(range, m.touchBps)).reduce((sum, m) => sum + m.share, 0);

// A row's priority from AnnexOne AI's demand (the Demand and Reordering of AI insights): what it sells a day at the touches the
// row counts, and so the days its stock there lasts, against the lead time of an order. High: it runs out before an order would
// arrive; Medium: within the lead time and the cover days after it; Low: later, or no demand lately (basis idle). A product never
// sold (or the plan not loaded) is judged by its gap instead: High when half its minimum or more is missing, Medium from a fifth.
export interface LowNeed { priority: Priority; basis: 'demand' | 'idle' | 'gap'; daily: number; daysLeft: number | null; lead: number; item?: ReorderItem }
export function lowNeed(row: LowRow, plan: ReorderPlan | null, items: Map<string, ReorderItem>): LowNeed {
 const item = items.get(row.product.id);
 if (!plan || !item || (item.urgency === 'idle' && !item.sales)) return { priority: priorityOf(row.held, row.min), basis: 'gap', daily: 0, daysLeft: null, lead: 0, item };
 const daily = (item.daily || item.perDay) * rangeShare(item.salesMix, row.range);
 const lead = Math.max(1, item.lead.days);
 if (!(daily > 0)) return { priority: 'low', basis: 'idle', daily: 0, daysLeft: null, lead, item };
 const daysLeft = Math.max(0, row.held) / daily;
 return { priority: daysLeft <= lead ? 'high' : daysLeft <= lead + plan.cover ? 'medium' : 'low', basis: 'demand', daily, daysLeft, lead, item };
}
const rank: Record<Priority, number> = { high: 0, medium: 1, low: 2 };
// The most urgent first: priority, then the fewest days left, then the biggest gap.
export const byNeed = (rows: LowRow[], need: (r: LowRow) => LowNeed) => [...rows].sort((a, b) => { const x = need(a), y = need(b); return rank[x.priority] - rank[y.priority] || (x.daysLeft ?? Infinity) - (y.daysLeft ?? Infinity) || (b.min - b.held) - (a.min - a.held); });
export const needWords = (n: LowNeed, grams: (mg: number) => string) => n.basis === 'gap' ? 'No sales yet: by how much is missing' : n.basis === 'idle' ? 'No demand lately' : `Sells ${grams(Math.round(n.daily))} a day · ${n.daysLeft! < 1 ? 'under a day' : `about ${Math.floor(n.daysLeft!)} day${Math.floor(n.daysLeft!) === 1 ? '' : 's'}`} left · order takes ${Math.round(n.lead)} day${Math.round(n.lead) === 1 ? '' : 's'}`;

// What to order for a row: the party (AI's pick: who it is usually ordered from, else the best margin; else whoever it was last
// ordered from or bought from), the touch (AI's purity in the row's range, else the last ordered, else the latest stock line, else the
// range's low end), the touch range to ask for (fromBps up to toBps: the row's range, else that touch exactly, toBps 0) and the weight
// (what is short of the minimum, or AI's quantity for the row's share of sales when more), whole grams.
export interface LowSuggestion { vendorId: string; touchBps: number; fromBps: number; toBps: number; weightMg: number; aiMg: number; shortMg: number }
export function suggestOrder(row: LowRow, item: ReorderItem | undefined, records: ERPRecord[], imitation: boolean): LowSuggestion {
 const fits = (t: number) => t > 0 && (!row.range || inRange(row.range, t));
 const pastOrders = records.filter(r => r.kind === 'orders' && r.type === 'purchase' && r.status !== 'cancelled' && r.lines.some(l => l.productId === row.product.id)).sort((a, b) => b.date.localeCompare(a.date));
 const bought = records.filter(r => r.kind === 'invoices' && r.type === 'purchase' && r.status !== 'draft' && r.lines.some(l => l.productId === row.product.id)).sort((a, b) => b.date.localeCompare(a.date));
 const touches = [
  ...[...(item?.purity ?? [])].sort((a, b) => b.share - a.share).map(p => p.touchBps),
  ...pastOrders.flatMap(o => (o.lines ?? []).filter(l => l.productId === row.product.id).map(l => l.stockTouchBps || (l.touchToBps ? Math.round((l.touchBps + l.touchToBps) / 2) : l.touchBps))),
  ...[...(row.product.stocks ?? [])].sort((a, b) => (b.addedAt ?? '').localeCompare(a.addedAt ?? '') || b.weightMg - a.weightMg).map(s => s.touchBps),
 ];
 const touchBps = imitation ? 0 : touches.find(fits) ?? row.range?.minTouchBps ?? 0;
 const [fromBps, toBps] = imitation ? [0, 0] : row.range ? [Math.max(1, row.range.minTouchBps), row.range.maxTouchBps] : [touchBps, 0];
 const shortMg = Math.max(0, row.min - row.held);
 const aiMg = Math.round((item?.qty || item?.planQty || 0) * rangeShare(item?.salesMix, row.range));
 const weightMg = Math.max(1000, Math.ceil(Math.max(shortMg, aiMg) / 1000) * 1000);
 return { vendorId: item?.vendor?.id || pastOrders[0]?.customerId || bought[0]?.customerId || '', touchBps, fromBps, toBps: toBps === fromBps ? 0 : toBps, weightMg, aiMg, shortMg };
}
