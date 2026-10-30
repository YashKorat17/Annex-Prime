import { fineTotals, grams, invoiceSign, invoiceTypes, paymentParts, signedGrams, type ERPRecord } from './types.ts';

export interface StatementRange { from?: string; to?: string }
export interface StatementEntry {
  id: string;
  date: string;
  reference: string;
  description: string;
  type: 'invoice' | 'payment';
  debitPaise: number;
  creditPaise: number;
  balancePaise: number;
  /** Fine moved by this entry and the running fine balance, in milligrams (positive = they owe us metal). */
  goldMg: number;
  silverMg: number;
  goldBalanceMg: number;
  silverBalanceMg: number;
}
export interface FineBalance { goldMg: number; silverMg: number }
export interface CustomerStatement {
  entries: StatementEntry[];
  openingPaise: number;
  debitPaise: number;
  creditPaise: number;
  closingPaise: number;
  openingFine: FineBalance;
  closingFine: FineBalance;
  from: string;
  to: string;
}

const postedInvoiceStates = new Set(['issued', 'partial', 'paid']);
const isDeleted = (record: ERPRecord) => Boolean((record as ERPRecord & { is_delete?: boolean }).is_delete);
const businessDate = (record: ERPRecord) => record.date || record.createdAt.slice(0, 10);

function validateDate(value: string, label: string) {
  const parsed = new Date(`${value}T12:00:00Z`);
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value) || Number.isNaN(parsed.getTime()) || parsed.toISOString().slice(0, 10) !== value) {
    throw new Error(`${label} must be a valid date.`);
  }
}

/** Computes a ledger from posted invoices and actual payment records, never invoice paid totals. */
export function buildCustomerStatement(customerId: string, records: ERPRecord[], range: StatementRange = {}): CustomerStatement {
  const from = range.from || '';
  const to = range.to || '';
  if (from) validateDate(from, 'Start date');
  if (to) validateDate(to, 'End date');
  if (from && to && from > to) throw new Error('Start date must be on or before the end date.');

  const invoices = records.filter(record => record.kind === 'invoices' && record.customerId === customerId && postedInvoiceStates.has(record.status) && !isDeleted(record));
  const invoiceIds = new Set(invoices.map(record => record.id));
  const candidates = records.filter(record => !isDeleted(record) && (
    (record.kind === 'invoices' && invoiceIds.has(record.id)) ||
    (record.kind === 'payments' && record.status === 'completed' && (record.customerId === customerId || invoiceIds.has(record.invoiceId)))
  ));

  const seen = new Set<string>();
  const ordered = candidates.filter(record => {
    if (seen.has(record.id)) return false;
    seen.add(record.id);
    if (!Number.isSafeInteger(record.amountPaise) || record.amountPaise < 0) throw new Error(`Invalid amount on ${record.code}.`);
    validateDate(businessDate(record), `Date on ${record.code}`);
    return true;
  }).sort((a, b) => businessDate(a).localeCompare(businessDate(b)) ||
    // Invoices precede payments on the same business date, including backdated entries.
    (a.kind === b.kind ? 0 : a.kind === 'invoices' ? -1 : 1) ||
    a.createdAt.localeCompare(b.createdAt) || a.id.localeCompare(b.id));

  // The customer's opening amount and fine are the balance before their first invoice or payment.
  const customer = records.find(record => record.kind === 'customers' && record.id === customerId);
  const customerOpening = customer?.openingPaise || 0;
  let gold = customer?.openingFineGoldMg || 0;
  let silver = customer?.openingFineSilverMg || 0;
  let openingFine: FineBalance = { goldMg: gold, silverMg: silver };
  if (!Number.isSafeInteger(customerOpening)) throw new Error('Invalid opening balance.');
  let openingPaise = customerOpening;
  let debitPaise = 0;
  let creditPaise = 0;
  let balancePaise = customerOpening;
  const entries: StatementEntry[] = [];
  for (const record of ordered) {
    const date = businessDate(record);
    if (to && date > to) continue;
    const { debit, credit, goldMg, silverMg, description } = movement(record, invoices);
    balancePaise += debit - credit;
    gold += goldMg;
    silver += silverMg;
    if (!Number.isSafeInteger(balancePaise)) throw new Error('Statement balance exceeds the supported range.');
    if (from && date < from) {
      openingPaise = balancePaise;
      openingFine = { goldMg: gold, silverMg: silver };
      continue;
    }
    debitPaise += debit;
    creditPaise += credit;
    entries.push({ id: record.id, date, reference: record.code, description,
      type: record.kind === 'invoices' ? 'invoice' : 'payment', debitPaise: debit, creditPaise: credit, balancePaise,
      goldMg, silverMg, goldBalanceMg: gold, silverBalanceMg: silver,
    });
  }
  return { entries, openingPaise, debitPaise, creditPaise, closingPaise: balancePaise, openingFine, closingFine: { goldMg: gold, silverMg: silver }, from, to };
}

/** Same signs as the API: invoices by type; payments received reduce, paid increase; a fine cut turns fine into an amount.
 * One payment can hold rows of cash, fine and fine cut: received cash is a credit and its fine cut a debit; paid is the reverse. */
function movement(record: ERPRecord, invoices: ERPRecord[]) {
  if (record.kind === 'invoices') {
    const sign = invoiceSign[record.type || 'sales'] ?? 1;
    const fine = fineTotals(record.lines || []);
    return { debit: sign > 0 ? record.amountPaise : 0, credit: sign < 0 ? record.amountPaise : 0, goldMg: sign * fine.gold, silverMg: sign * fine.silver,
      description: `${invoiceTypes[record.type || 'sales'] || 'Sales'} invoice${record.noTax ? ' · without tax' : ''}` };
  }
  const sign = record.direction === 'paid' ? -1 : 1;
  const cash = record.amountPaise || 0, cut = record.cutPaise || 0;
  const fine = -sign * ((record.fineMg || 0) + (record.cutFineMg || 0));
  const invoice = invoices.find(row => row.id === record.invoiceId);
  const detail = paymentParts(record).map(p => p.label === 'Fine' ? `Fine ${record.metal}` : p.label).join(' + ') || 'Payment';
  return { debit: sign > 0 ? cut : cash, credit: sign > 0 ? cash : cut, goldMg: record.metal === 'Silver' ? 0 : fine, silverMg: record.metal === 'Silver' ? fine : 0,
    description: `${sign > 0 ? 'Received' : 'Paid'} · ${detail}${invoice ? ` / ${invoice.code}` : ''}` };
}

export interface StatementPart { entries: StatementEntry[]; debitPaise: number; creditPaise: number; goldMg: number; silverMg: number }
/** A statement in its two parts, invoices and payments, each with its own totals. */
export function statementParts(s: CustomerStatement): { invoices: StatementPart; payments: StatementPart } {
  const part = (type: StatementEntry['type']) => {
    const entries = s.entries.filter(e => e.type === type);
    const sum = (key: 'debitPaise' | 'creditPaise' | 'goldMg' | 'silverMg') => entries.reduce((t, e) => t + e[key], 0);
    return { entries, debitPaise: sum('debitPaise'), creditPaise: sum('creditPaise'), goldMg: sum('goldMg'), silverMg: sum('silverMg') };
  };
  return { invoices: part('invoice'), payments: part('payment') };
}

export interface MetalEntry { id: string; date: string; reference: string; name: string; source: string; inMg: number; outMg: number; balanceMg: number }
export interface MetalStatement { entries: MetalEntry[]; openingMg: number; inMg: number; outMg: number; closingMg: number; from: string; to: string }

/** The metal stock ledger of one metal: every entry (by hand or from a fine payment) with the running balance.
 * Stock checks show what was weighed against the computer's stock and move nothing.
 * Deleted entries were reversed, so they are left out; the opening balance covers entries before the start date. */
export function buildMetalStatement(records: ERPRecord[], metal: string, range: StatementRange = {}): MetalStatement {
  const from = range.from || '', to = range.to || '';
  if (from) validateDate(from, 'Start date');
  if (to) validateDate(to, 'End date');
  if (from && to && from > to) throw new Error('Start date must be on or before the end date.');
  const rows = records.filter(r => r.kind === 'commodities' && r.metal === metal && !isDeleted(r))
    .sort((a, b) => businessDate(a).localeCompare(businessDate(b)) || a.createdAt.localeCompare(b.createdAt) || a.id.localeCompare(b.id));
  let balance = 0, openingMg = 0, inMg = 0, outMg = 0;
  const entries: MetalEntry[] = [];
  for (const r of rows) {
    const date = businessDate(r);
    if (to && date > to) continue;
    const check = r.direction === 'check';
    const signed = check ? 0 : r.direction === 'out' ? -r.weightMg : r.weightMg;
    balance += signed;
    if (from && date < from) { openingMg = balance; continue; }
    if (signed > 0) inMg += signed; else outMg -= signed;
    const source = check ? `Physical ${grams(r.weightMg)} · computer ${grams(r.bookMg)} · difference ${signedGrams(r.weightMg - r.bookMg)}` : r.paymentId ? `Fine payment · ${r.customerName}` : 'By hand';
    entries.push({ id: r.id, date, reference: r.code, name: r.name, source, inMg: Math.max(signed, 0), outMg: Math.max(-signed, 0), balanceMg: balance });
  }
  return { entries, openingMg, inMg, outMg, closingMg: balance, from, to };
}

export const statementMoney = (paise: number) => new Intl.NumberFormat('en-IN', {
  style: 'currency', currency: 'INR', minimumFractionDigits: 2, maximumFractionDigits: 2,
}).format(paise / 100);
