// The books' own rules, apart from the pages that use them: each takes the data it works on as parameters and reads
// nothing else, so one function serves every page. They mirror the API's (backend/internal/algorithms/settle.go), so
// a bill reads the same on screen, on AES and in the API's notices.
//
// Settling bills: which of a party's bills its payments paid. A payment may name the bill it pays (a link set by hand),
// but most do not. Amount (paise) and fine (mg) settle apart.
//  1. What a payment linked to a bill paid stays on that bill.
//  2. A payment that pays exactly what one bill still asks (its amount and its fine), dated on or after it, pays that
//     bill: the oldest such bill.
//  3. What is left pays the oldest bills first (first in, first out).
// With owed (the party's balance as the books hold it, which also counts opening balances, returns and fine cuts), the
// payments pay no more than the bills ask beyond it: the newest bills hold what is still owed.
import { amountOf, docFine, fineOf, invoiceSign, today as todayOf, type ERPRecord } from './types';

export interface SettleBill { id: string; date: string; amountPaise: number; fineMg: number; linkedPaise?: number; linkedFineMg?: number; paid?: boolean }
export interface SettleCredit { id: string; date: string; amountPaise: number; fineMg: number }
export interface SettleOwed { amountPaise: number; fineMg: number }
export interface SettleInput { bills: SettleBill[]; credits?: SettleCredit[]; owed?: SettleOwed; today?: string }
export type BillState = 'paid' | 'partial' | 'unpaid';
export interface SettledBill { id: string; paidPaise: number; paidFineMg: number; duePaise: number; dueFineMg: number; status: BillState; exact: boolean; credits: string[]; ageDays: number }
export interface SettleResult { bills: SettledBill[]; advancePaise: number; advanceFineMg: number; duePaise: number; dueFineMg: number; oldestOpen: string; oldestOpenDays: number; open: number }

const clamp = (v: number, lo: number, hi: number) => Math.min(Math.max(v, lo), hi);
/** Whole days from one YYYY-MM-DD date to another; 0 when either is not a date or to is earlier. */
export function daysBetween(from: string, to: string) {
 const a = Date.parse(`${from.slice(0, 10)}T00:00:00Z`), b = Date.parse(`${to.slice(0, 10)}T00:00:00Z`);
 return Number.isNaN(a) || Number.isNaN(b) || b < a ? 0 : Math.round((b - a) / 86400000);
}

/** Which bills the payments paid (see the rules above). The bills come back in the order sent. */
export function settle(input: SettleInput): SettleResult {
 const on = input.today || todayOf();
 const bills = input.bills;
 const order = bills.map((_, i) => i).sort((a, b) => bills[a].date.localeCompare(bills[b].date) || a - b);
 let askPaise = 0, askFine = 0;
 const out: SettledBill[] = bills.map(b => {
  let paidPaise = clamp(b.linkedPaise ?? 0, 0, Math.max(b.amountPaise, 0)), paidFineMg = clamp(b.linkedFineMg ?? 0, 0, Math.max(b.fineMg, 0));
  if (b.paid) { paidPaise = Math.max(b.amountPaise, 0); paidFineMg = Math.max(b.fineMg, 0); }
  const s: SettledBill = { id: b.id, paidPaise, paidFineMg, duePaise: Math.max(b.amountPaise, 0) - paidPaise, dueFineMg: Math.max(b.fineMg, 0) - paidFineMg, status: 'unpaid', exact: false, credits: [], ageDays: daysBetween(b.date, on) };
  askPaise += s.duePaise; askFine += s.dueFineMg;
  return s;
 });
 let poolPaise = 0, poolFine = 0;
 if (input.owed) {
  poolPaise = Math.max(askPaise - Math.max(input.owed.amountPaise, 0), 0) + Math.max(-input.owed.amountPaise, 0);
  poolFine = Math.max(askFine - Math.max(input.owed.fineMg, 0), 0) + Math.max(-input.owed.fineMg, 0);
 } else for (const c of input.credits ?? []) { poolPaise += Math.max(c.amountPaise, 0); poolFine += Math.max(c.fineMg, 0); }
 // Rule 2: a payment that pays exactly one bill's due.
 const credits = [...(input.credits ?? [])].map((c, i) => [c, i] as const).sort((a, b) => a[0].date.localeCompare(b[0].date) || a[1] - b[1]).map(([c]) => c);
 for (const c of credits) {
  if ((c.amountPaise <= 0 && c.fineMg <= 0) || c.amountPaise < 0 || c.fineMg < 0 || c.amountPaise > poolPaise || c.fineMg > poolFine) continue;
  for (const i of order) {
   const s = out[i];
   if (s.duePaise === c.amountPaise && s.dueFineMg === c.fineMg && (!c.date || bills[i].date <= c.date)) {
    s.paidPaise += s.duePaise; s.paidFineMg += s.dueFineMg; s.duePaise = 0; s.dueFineMg = 0; s.exact = true; s.credits.push(c.id);
    poolPaise -= c.amountPaise; poolFine -= c.fineMg;
    break;
   }
  }
 }
 // Rule 3: the rest, oldest bill first.
 for (const i of order) {
  const s = out[i];
  const p = Math.min(s.duePaise, poolPaise); if (p > 0) { s.paidPaise += p; s.duePaise -= p; poolPaise -= p; }
  const f = Math.min(s.dueFineMg, poolFine); if (f > 0) { s.paidFineMg += f; s.dueFineMg -= f; poolFine -= f; }
 }
 const res: SettleResult = { bills: out, advancePaise: poolPaise, advanceFineMg: poolFine, duePaise: 0, dueFineMg: 0, oldestOpen: '', oldestOpenDays: 0, open: 0 };
 for (const i of order) {
  const s = out[i];
  s.status = s.duePaise <= 0 && s.dueFineMg <= 0 ? 'paid' : s.paidPaise > 0 || s.paidFineMg > 0 ? 'partial' : 'unpaid';
  if (s.status !== 'paid') { res.open++; res.duePaise += s.duePaise; res.dueFineMg += s.dueFineMg; if (!res.oldestOpen) { res.oldestOpen = bills[i].date; res.oldestOpenDays = s.ageDays; } }
 }
 return res;
}

/** Whether a party is due a reminder: it owes at least minPaise and minFineMg (0: any; one of the two must be owed) and
 * its last payment is more than days old; with no payment yet, its first bill. A new bill does not restart the count:
 * only a payment does. Gives how many days. */
export function dueAlert(owedPaise: number, owedFineMg: number, minPaise: number, minFineMg: number, lastPayment: string, firstBill: string, on: string, days: number): { on: boolean; days: number } {
 if (days < 1 || (owedPaise <= 0 && owedFineMg <= 0) || owedPaise < minPaise || owedFineMg < minFineMg) return { on: false, days: 0 };
 const since = lastPayment || firstBill;
 if (!since) return { on: false, days: 0 };
 const age = daysBetween(since, on);
 return { on: age > days, days: age };
}

// ---------- The company's own books, shaped for the rules above ----------

/** A settled invoice in the app's words: paid, partial (part paid) or issued (unpaid). */
export const billStatus = (s: BillState) => s === 'unpaid' ? 'issued' : s;
const posted = (r: ERPRecord) => r.kind === 'invoices' && !r.is_delete && ['issued', 'partial', 'paid'].includes(r.status);

/** Every posted invoice's settled state, by invoice ID: each party's bills of one metal and one side (what they owe us,
 * or we owe them) settled against its payments that name no bill and its balance in the books. */
export function invoiceStates(records: ERPRecord[], on = todayOf()): Map<string, SettledBill> {
 const groups = new Map<string, { party: string; metal: string; sign: number; bills: ERPRecord[]; credits: SettleCredit[] }>();
 const parties = new Map<string, ERPRecord>();
 for (const r of records) if (r.kind === 'customers' && !r.is_delete) parties.set(r.id, r);
 const group = (party: string, metal: string, sign: number) => { const key = `${party}|${metal}|${sign}`; let g = groups.get(key); if (!g) groups.set(key, g = { party, metal, sign, bills: [], credits: [] }); return g; };
 for (const r of records) {
  if (posted(r) && r.customerId) { const sign = invoiceSign[r.type || 'sales'] ?? 1; if (sign === 1 || sign === -1) group(r.customerId, r.metal, sign).bills.push(r); }
  else if (r.kind === 'payments' && !r.is_delete && r.status === 'completed' && r.customerId && !r.invoiceId) group(r.customerId, r.metal, r.direction === 'paid' ? -1 : 1).credits.push({ id: r.id, date: r.date, amountPaise: r.amountPaise, fineMg: r.fineMg });
 }
 const out = new Map<string, SettledBill>();
 for (const g of groups.values()) {
  if (!g.bills.length) continue;
  const party = parties.get(g.party);
  const owed = party ? { amountPaise: Math.max(g.sign * amountOf(party, g.metal), 0), fineMg: Math.max(g.sign * fineOf(party, g.metal), 0) } : undefined;
  const res = settle({ today: on, owed, credits: g.credits, bills: g.bills.map(b => ({ id: b.id, date: b.date, amountPaise: b.amountPaise, fineMg: docFine(b), linkedPaise: b.paidPaise, paid: b.status === 'paid' })) });
  for (const b of res.bills) out.set(b.id, b);
 }
 return out;
}

// One settling per list of records: every row of a page asks, and the list changes only when the books do.
let last: { records: ERPRecord[]; states: Map<string, SettledBill> } | null = null;
/** An invoice's paid state as the rules settle it (the stored status for anything else). */
export function payState(r: ERPRecord, records: ERPRecord[]): string {
 if (!posted(r)) return r.status;
 if (last?.records !== records) last = { records, states: invoiceStates(records) };
 const s = last.states.get(r.id);
 return s ? billStatus(s.status) : r.status;
}
/** The settled bill itself (what it still asks), when it is a posted invoice. */
export function settledOf(r: ERPRecord, records: ERPRecord[]): SettledBill | undefined {
 if (!posted(r)) return undefined;
 if (last?.records !== records) last = { records, states: invoiceStates(records) };
 return last.states.get(r.id);
}

/** A customer's dues in one metal: what is still owed (bills less payments, as the books hold it), its first and last
 * bill, its last payment to us, the days since that payment (with none yet, the first bill), the bills still open and
 * whether the dues setting calls for a reminder. */
export function customerDues(customer: ERPRecord, records: ERPRecord[], metal: string, rule: { days: number; minPaise: number; minFineMg: number }, on = todayOf()) {
 const mine = records.filter(r => r.customerId === customer.id && r.metal === metal && !r.is_delete);
 const billDates = mine.filter(posted).map(r => r.date).sort();
 const firstBill = billDates[0] ?? '', lastBill = billDates.at(-1) ?? '';
 // Payments the customer made, not ones paid out to it.
 const lastPayment = mine.filter(r => r.kind === 'payments' && r.status === 'completed' && r.direction !== 'paid').map(r => r.date).sort().at(-1) ?? '';
 const owedPaise = amountOf(customer, metal), owedFineMg = fineOf(customer, metal);
 const alert = dueAlert(owedPaise, owedFineMg, rule.minPaise, rule.minFineMg, lastPayment, firstBill, on, rule.days);
 const open = mine.filter(r => posted(r) && (invoiceSign[r.type || 'sales'] ?? 1) === 1).map(r => ({ r, s: settledOf(r, records) })).filter(x => x.s && x.s.status !== 'paid');
 const since = daysBetween(lastPayment || firstBill || on, on);
 return { owedPaise, owedFineMg, firstBill, lastBill, lastPayment, since, alert, open };
}
