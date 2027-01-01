// Product pickers on bills put the most wanted products first among equally close matches: the ones searched for and
// picked most often (counted on this device, per company), then the ones on the most bill lines.
const key = (tid: string) => `annex:picks:${tid}`;
function picks(tid: string): Record<string, number> { try { return JSON.parse(localStorage.getItem(key(tid)) || '{}') ?? {}; } catch { return {}; } }
export function countPick(tid: string, id: string) { if (!id) return; try { const p = picks(tid); p[id] = (p[id] ?? 0) + 1; localStorage.setItem(key(tid), JSON.stringify(p)); } catch { /* no storage */ } }
// What the bills before a new one say (the server's related.rs, hints): each product's last rates by kind of rate, newest first, and the
// number of bill lines it is on. A rate is in paise, with a tenth where it has a third decimal (425.2 is ₹4.252; rateRupees reads it).
export interface BillHints { rates: Record<string, Record<string, number[]>>; billed: Record<string, number> }
// Searches weigh first and bill lines second: a hundred thousand lines never outweigh one more pick.
export function productRank(tid: string, billed: Record<string, number>): (id: string) => number {
 const searched = picks(tid);
 return id => (searched[id] ?? 0) * 100000 + Math.min(billed[id] ?? 0, 99999);
}
/** The products most wanted, best first as productRank orders them, at most n: what a picker that does not hold every product shows
 * before anything is typed. */
export function mostWanted(tid: string, billed: Record<string, number>, n: number): string[] {
 const rank = productRank(tid, billed);
 return [...new Set([...Object.keys(picks(tid)), ...Object.keys(billed)])].filter(id => !id.startsWith('box:')).sort((a, b) => rank(b) - rank(a)).slice(0, n);
}
