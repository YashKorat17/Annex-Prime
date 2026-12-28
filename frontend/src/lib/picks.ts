// Product pickers on bills put the most wanted products first among equally close matches: the ones searched for and
// picked most often (counted on this device, per company), then the ones on the most bill lines.
const key = (tid: string) => `annex:picks:${tid}`;
function picks(tid: string): Record<string, number> { try { return JSON.parse(localStorage.getItem(key(tid)) || '{}') ?? {}; } catch { return {}; } }
export function countPick(tid: string, id: string) { if (!id) return; try { const p = picks(tid); p[id] = (p[id] ?? 0) + 1; localStorage.setItem(key(tid), JSON.stringify(p)); } catch { /* no storage */ } }
// What the bills before a new one say (the server's related.rs, hints): each product's last rates by kind of rate, newest first, and the
// number of bill lines it is on.
export interface BillHints { rates: Record<string, Record<string, number[]>>; billed: Record<string, number> }
// Searches weigh first and bill lines second: a hundred thousand lines never outweigh one more pick.
export function productRank(tid: string, billed: Record<string, number>): (id: string) => number {
 const searched = picks(tid);
 return id => (searched[id] ?? 0) * 100000 + Math.min(billed[id] ?? 0, 99999);
}
