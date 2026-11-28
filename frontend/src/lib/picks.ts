import type { ERPRecord } from './types';

// Product pickers on bills put the most wanted products first among equally close matches: the ones searched for and
// picked most often (counted on this device, per company), then the ones on the most bill lines.
const key = (tid: string) => `annex:picks:${tid}`;
function picks(tid: string): Record<string, number> { try { return JSON.parse(localStorage.getItem(key(tid)) || '{}') ?? {}; } catch { return {}; } }
export function countPick(tid: string, id: string) { if (!id) return; try { const p = picks(tid); p[id] = (p[id] ?? 0) + 1; localStorage.setItem(key(tid), JSON.stringify(p)); } catch { /* no storage */ } }
const billed = new Set(['invoices', 'retail', 'estimates', 'orders']);
// Searches weigh first and bill lines second: a hundred thousand lines never outweigh one more pick.
export function productRank(tid: string, records: ERPRecord[]): (id: string) => number {
 const used: Record<string, number> = {}, searched = picks(tid);
 for (const r of records) if (billed.has(r.kind)) for (const l of r.lines ?? []) if (l.productId) used[l.productId] = (used[l.productId] ?? 0) + 1;
 return id => (searched[id] ?? 0) * 100000 + Math.min(used[id] ?? 0, 99999);
}
