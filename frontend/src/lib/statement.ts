import { amountOf, cutKgPaise, docFine, fineOf, gramRatePaise, grams, gstRows, invoiceSign, invoiceTypes, isCommission, money, moneyRate, oldestFirst, partsOf, paymentParts, percent, retailRate, retailRateMilli, samplesMg, signedGrams, unitRate, workLabel, workPieces, type Company, type ERPRecord, type Line, type WeightUnit } from './types.ts';

/** detail: the customer's statement lists what is in each bill and payment (statementLines), on the page and in its PDF. */
export interface StatementRange { from?: string; to?: string; detail?: boolean }
export interface StatementEntry {
  id: string;
  date: string;
  reference: string;
  description: string;
  type: 'invoice' | 'payment' | 'work';
  debitPaise: number;
  creditPaise: number;
  balancePaise: number;
  /** Fine of the statement's metal moved by this entry and the running fine balance, in milligrams (positive = they owe us metal). */
  fineMg: number;
  fineBalanceMg: number;
  record: ERPRecord;
}
export interface CustomerStatement {
  entries: StatementEntry[];
  openingPaise: number;
  debitPaise: number;
  creditPaise: number;
  closingPaise: number;
  openingFine: number;
  closingFine: number;
  from: string;
  to: string;
}

const postedInvoiceStates = new Set(['issued', 'partial', 'paid']);
const isDeleted = (record: ERPRecord) => Boolean((record as ERPRecord & { is_delete?: boolean }).is_delete);
const businessDate = (record: ERPRecord) => record.date;

function validateDate(value: string, label: string) {
  const parsed = new Date(`${value}T12:00:00Z`);
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value) || Number.isNaN(parsed.getTime()) || parsed.toISOString().slice(0, 10) !== value) {
    throw new Error(`${label} must be a valid date.`);
  }
}

/** Computes a ledger from posted invoices and actual payment records, never invoice paid totals. Amounts and fine are of one metal: another metal's bills and payments never show in it. */
export function buildCustomerStatement(customerId: string, records: ERPRecord[], range: StatementRange = {}, metal = 'Gold'): CustomerStatement {
  const from = range.from || '';
  const to = range.to || '';
  if (from) validateDate(from, 'Start date');
  if (to) validateDate(to, 'End date');
  if (from && to && from > to) throw new Error('Start date must be on or before the end date.');

  const invoices = records.filter(record => record.kind === 'invoices' && record.metal === metal && record.customerId === customerId && postedInvoiceStates.has(record.status) && !isDeleted(record));
  // By id: a payment finds its invoice at once, however many bills the customer has.
  const invoiceIds = new Map(invoices.map(record => [record.id, record]));
  const candidates = oldestFirst(records).filter(record => !isDeleted(record) && (
    (record.kind === 'invoices' && invoiceIds.has(record.id)) ||
    (record.kind === 'payments' && record.metal === metal && record.status === 'completed' && (record.customerId === customerId || invoiceIds.has(record.invoiceId))) ||
    (record.kind === 'works' && record.metal === metal && record.processCustomerId === customerId && !record.processChargeSettled && (record.processCustomerAmountPaise ?? 0) > 0)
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
    (a.kind === b.kind ? 0 : a.kind === 'invoices' ? -1 : 1));

  // The customer's opening amount and fine are the balance before their first invoice or payment.
  const customer = records.find(record => record.kind === 'customers' && record.id === customerId);
  const customerOpening = customer ? amountOf(customer, metal, true) : 0;
  let fine = customer ? fineOf(customer, metal, true) : 0;
  let openingFine = fine;
  if (!Number.isSafeInteger(customerOpening)) throw new Error('Invalid opening balance.');
  let openingPaise = customerOpening;
  let debitPaise = 0;
  let creditPaise = 0;
  let balancePaise = customerOpening;
  const entries: StatementEntry[] = [];
  for (const record of ordered) {
    const date = businessDate(record);
    if (to && date > to) continue;
    const { debit, credit, fineMg: moved, description } = movement(record, invoiceIds);
    const fineMg = record.metal === metal ? moved : 0;
    balancePaise += debit - credit;
    fine += fineMg;
    if (!Number.isSafeInteger(balancePaise)) throw new Error('Statement balance exceeds the supported range.');
    if (from && date < from) {
      openingPaise = balancePaise;
      openingFine = fine;
      continue;
    }
    debitPaise += debit;
    creditPaise += credit;
    entries.push({ id: record.id, date, reference: record.code, description,
      type: record.kind === 'invoices' ? 'invoice' : record.kind === 'works' ? 'work' : 'payment', debitPaise: debit, creditPaise: credit, balancePaise,
      fineMg, fineBalanceMg: fine, record,
    });
  }
  return { entries, openingPaise, debitPaise, creditPaise, closingPaise: balancePaise, openingFine, closingFine: fine, from, to };
}

/** Same signs as the API: invoices by type; payments received reduce, paid increase; a fine cut turns fine into an amount.
 * One payment can hold rows of cash, fine and fine cut: received cash is a credit and its fine cut a debit; paid is the reverse. */
function movement(record: ERPRecord, invoices: Map<string, ERPRecord>) {
  if (record.kind === 'works') {
    const debit = record.processCustomerAmountPaise || 0;
    return { debit, credit: 0, fineMg: 0, description: `Process work · ${record.code}` };
  }
  if (record.kind === 'invoices') {
    const sign = invoiceSign[record.type || 'sales'] ?? 1;
    return { debit: sign > 0 ? record.amountPaise : 0, credit: sign < 0 ? record.amountPaise : 0, fineMg: sign * docFine(record),
      description: `${invoiceTypes[record.type || 'sales'] || 'Sales'} invoice${record.noTax ? ' · without tax' : ''}` };
  }
  const sign = record.direction === 'paid' ? -1 : 1;
  const cash = record.amountPaise || 0, cut = record.cutPaise || 0;
  const fine = -sign * ((record.fineMg || 0) + (record.cutFineMg || 0));
  const invoice = invoices.get(record.invoiceId);
  const detail = paymentParts(record).map(p => p.label === 'Fine' ? `Fine ${record.metal}` : p.label).join(' + ') || 'Payment';
  return { debit: sign > 0 ? cut : cash, credit: sign > 0 ? cash : cut, fineMg: fine,
    description: `${sign > 0 ? 'Received' : 'Paid'} · ${detail}${invoice ? ` / ${invoice.code}` : ''}` };
}

export interface StatementPart { entries: StatementEntry[]; debitPaise: number; creditPaise: number; fineMg: number }
/** A statement in its two parts, invoices and payments, each with its own totals. */
export function statementParts(s: CustomerStatement): { invoices: StatementPart; payments: StatementPart } {
  const part = (type: StatementEntry['type']) => {
    const entries = s.entries.filter(e => type === 'invoice' ? (e.type === 'invoice' || e.type === 'work') : e.type === type);
    const sum = (key: 'debitPaise' | 'creditPaise' | 'fineMg') => entries.reduce((t, e) => t + e[key], 0);
    return { entries, debitPaise: sum('debitPaise'), creditPaise: sum('creditPaise'), fineMg: sum('fineMg') };
  };
  return { invoices: part('invoice'), payments: part('payment') };
}

/** One row of a detailed statement, under the entry it is part of: a product on a bill, the bill's discount or tax, a row of a
 * payment, or the work a customer is charged for. Fine and money carry the entry's signs (plus: the customer owes more), so an
 * entry's rows always add up to the entry. */
export interface StatementLine { name: string; note: string; weightMg: number; pieces: number; touch: string; fineMg: number; rate: string; paise: number }

// What a bill's line was charged at, as the bill itself reads.
function lineRate(l: Line, unit: WeightUnit, gram: WeightUnit) {
  const byGram = (paise: number, milli?: number) => `${gram === 'kg' ? money(gramRatePaise('kg', paise, milli)) : moneyRate(paise, milli)} / ${gram}`;
  if (l.rateType === 'piece') return `${l.pieces} pc × ${moneyRate(l.ratePaise, l.rateMilli)}`;
  if (l.rateType === 'qty') return !l.netWeightMg && l.pieces ? `${moneyRate(l.ratePaise, l.rateMilli)} / pc` : byGram(l.ratePaise, l.rateMilli);
  if (l.rateType === 'retail') {
    const labour = l.retailUnit ? `${moneyRate(l.ratePaise, l.rateMilli)} / pc` : byGram(l.ratePaise, l.rateMilli);
    return l.retailUnit === 'fixed' ? labour : `${gram === 'kg' ? byGram(retailRate(l), retailRateMilli(l)) : byGram(retailRate(l))} + ${labour} labour`;
  }
  return l.ratePaise ? unitRate(l.ratePaise, unit) : '';
}

/** What is in an entry, row by row: the lines of a bill with its discount and tax, the rows of a payment, or a charged work.
 * unit: what the metal's rates by weight read per, and gram: what those kept by the gram do (With Tax and retail lines). The page and the PDF both draw these rows. */
export function statementLines(entry: StatementEntry, unit: WeightUnit, gram: WeightUnit = 'g'): StatementLine[] {
  const r = entry.record, rows: StatementLine[] = [];
  const add = (row: Partial<StatementLine>) => rows.push({ name: '', note: '', weightMg: 0, pieces: 0, touch: '', fineMg: 0, rate: '', paise: 0, ...row });
  if (r.kind === 'works') add({ name: r.name || 'Process work', weightMg: r.netMg || r.weightMg, pieces: workPieces(r), paise: entry.debitPaise });
  else if (r.kind === 'invoices') {
    const sign = invoiceSign[r.type || 'sales'] ?? 1;
    // A rate counted in pieces says how many itself.
    for (const l of r.lines) add({ name: l.label || l.description, weightMg: l.netWeightMg || l.weightMg, pieces: l.rateType === 'piece' ? 0 : l.pieces, rate: lineRate(l, unit, gram), paise: sign * l.amountPaise,
      note: l.bagWeightMg || samplesMg(l, true) ? [`Gross ${grams(l.weightMg)}`, l.bagWeightMg && `bags ${grams(l.bagWeightMg)}`, samplesMg(l, true) && `purity sample ${grams(samplesMg(l, true))}`].filter(Boolean).join(' · ') : '', touch: l.touchBps ? `${percent(l.touchBps)}${l.wastageBps ? ` + ${percent(l.wastageBps)}` : ''}` : '',
      fineMg: l.metal === r.metal ? sign * l.fineMg : 0 });
    if (r.discountPaise) add({ name: 'Discount', paise: -sign * r.discountPaise });
    if (!r.noTax) for (const t of gstRows(r.lines, r.igst)) add({ name: t.label, paise: sign * t.paise });
  } else {
    const sign = r.direction === 'paid' ? -1 : 1;
    for (const p of partsOf(r)) {
      const metal = { weightMg: p.weightMg ?? 0, touch: p.weightMg && p.touchBps ? percent(p.touchBps) : '', fineMg: -sign * p.fineMg };
      if (p.mode === 'cash') add({ name: p.method || 'Cash', paise: -sign * p.amountPaise });
      else if (p.mode === 'fine') add({ name: `Fine ${r.metal.toLowerCase()}`, ...metal });
      else add({ name: 'Fine cut', ...metal, rate: unitRate(cutKgPaise(p), unit), paise: sign * p.amountPaise });
    }
  }
  // An old bill whose lines do not reach its total (it was rounded by hand) says so, rather than not adding up.
  const restPaise = entry.debitPaise - entry.creditPaise - rows.reduce((t, x) => t + x.paise, 0), restFine = entry.fineMg - rows.reduce((t, x) => t + x.fineMg, 0);
  if (restPaise || restFine) add({ name: 'Round off', paise: restPaise, fineMg: restFine });
  return rows;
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
  const rows = oldestFirst(records).filter(r => r.kind === 'commodities' && r.metal === metal && !isDeleted(r))
    .sort((a, b) => businessDate(a).localeCompare(businessDate(b)));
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

const moneyFormat = new Intl.NumberFormat('en-IN', { style: 'currency', currency: 'INR', minimumFractionDigits: 2, maximumFractionDigits: 2 });
export const statementMoney = (paise: number) => moneyFormat.format(paise / 100);

/** One line of an employee's statement: a work (what we owe them for it) or a work payment, with the balance after it. */
export interface WorkEntry {
  id: string;
  date: string;
  reference: string;
  kind: 'work' | 'wage';
  /** A work's template (or Affiliate commission); "Work payment" for a payment. */
  title: string;
  /** A work's name; a payment's method. */
  name: string;
  weightMg: number;
  netMg: number;
  fineMg: number;
  pieces: number;
  /** Unfinished: given out and not back, so it has no amount yet. */
  open: boolean;
  workPaise: number;
  paidPaise: number;
  /** The employee's balance after this entry: negative = owed to the employee, positive = an advance they owe. */
  balancePaise: number;
  balanceFineMg: number;
  record: ERPRecord;
}
/** An employee's work under one template in the period, added up. */
export interface WorkTotals { key: string; name: string; works: number; open: number; weightMg: number; netMg: number; fineMg: number; pieces: number; amountPaise: number }
export interface EmployeeStatement {
  entries: WorkEntry[];
  templates: WorkTotals[];
  openingPaise: number;
  workPaise: number;
  paidPaise: number;
  closingPaise: number;
  openingFine: number;
  fineMg: number;
  paidFineMg: number;
  closingFine: number;
  works: number;
  open: number;
  wages: number;
  weightMg: number;
  netMg: number;
  pieces: number;
  from: string;
  to: string;
}
/** after: the id of a work payment; it and everything before it count in the opening balance (a pay slip since the last payment). */
export interface WorkRange extends StatementRange { after?: string }

// An employee's works and work payments, oldest first: by date, and one day's in the order they were made. A work saved as pending has
// posted nothing yet, so it is on no statement or pay slip until it is finished (as a Pending invoice is on no customer's).
const employeeRows = (employeeId: string, records: ERPRecord[]) =>
  oldestFirst(records).filter(r => (r.kind === 'works' || r.kind === 'wages') && r.customerId === employeeId && r.status !== 'draft' && !isDeleted(r)).sort((a, b) => a.date.localeCompare(b.date));

/** An employee's latest work payment (the last one made on the latest day), which a pay slip counts from. */
export const lastWage = (employeeId: string, records: ERPRecord[]) => employeeRows(employeeId, records).filter(r => r.kind === 'wages').at(-1);

/** An employee's account: the opening balance (their opening, everything before the start date or up to `after`), every work and work
 * payment in the period with the running balance, and their work added up template by template. Works credit the employee (we owe them)
 * and payments debit them, as the API books them; unfinished works have no amount until they come back. */
export function buildEmployeeStatement(employee: ERPRecord, records: ERPRecord[], company: Company, range: WorkRange = {}, metal?: string): EmployeeStatement {
  const from = range.from || '', to = range.to || '';
  if (from) validateDate(from, 'Start date');
  if (to) validateDate(to, 'End date');
  if (from && to && from > to) throw new Error('Start date must be on or before the end date.');
  const rows = employeeRows(employee.id, records);
  const cut = range.after ? rows.findIndex(r => r.id === range.after) : -1;
  const activeMetal = metal || employee.metal || rows.find(r => r.kind === 'works' && r.metal)?.metal || '';
  let balance = employee.openingPaise || 0, openingPaise = balance;
  let balanceFine = activeMetal ? fineOf(employee, activeMetal, true) : 0, openingFine = balanceFine;
  const entries: WorkEntry[] = [], templates = new Map<string, WorkTotals>();
  const s = { workPaise: 0, paidPaise: 0, works: 0, open: 0, wages: 0, weightMg: 0, netMg: 0, fineMg: 0, paidFineMg: 0, pieces: 0 };
  for (const [i, r] of rows.entries()) {
    if (to && r.date > to) continue;
    if (!Number.isSafeInteger(r.amountPaise)) throw new Error(`Invalid amount on ${r.code}.`);
    const work = r.kind === 'works';
    const inMetal = !activeMetal || !r.metal || r.metal === activeMetal;
    const fine = work && r.type === 'diff' && inMetal
      ? r.fineMg ?? 0
      : !work && inMetal
        ? -(r.fineMg ?? 0)
        : 0;
    balance += work ? -r.amountPaise : r.amountPaise;
    balanceFine += fine;
    if (i <= cut || (from && r.date < from)) { openingPaise = balance; openingFine = balanceFine; continue; }
    const netMg = work ? r.netMg ?? 0 : 0, pieces = work ? workPieces(r) : 0, open = work && !!r.open;
    const title = work ? workLabel(r, company) : 'Work payment';
    entries.push({ id: r.id, date: r.date, reference: r.code, kind: work ? 'work' : 'wage', title, name: work ? r.name : r.method, weightMg: work ? r.weightMg : 0, netMg, fineMg: fine, pieces, open,
      workPaise: work ? r.amountPaise : 0, paidPaise: work ? 0 : r.amountPaise, balancePaise: balance, balanceFineMg: balanceFine, record: r });
    if (!work) { s.wages++; s.paidPaise += r.amountPaise; if (inMetal) s.paidFineMg += r.fineMg ?? 0; continue; }
    s.works++; s.open += Number(open); s.weightMg += r.weightMg; s.netMg += netMg; s.fineMg += fine; s.pieces += pieces; s.workPaise += r.amountPaise;
    const key = isCommission(r) ? 'commission' : r.templateId || r.type;
    const t = templates.get(key) ?? { key, name: title, works: 0, open: 0, weightMg: 0, netMg: 0, fineMg: 0, pieces: 0, amountPaise: 0 };
    t.works++; t.open += Number(open); t.weightMg += r.weightMg; t.netMg += netMg; t.fineMg += fine; t.pieces += pieces; t.amountPaise += r.amountPaise;
    templates.set(key, t);
  }
  return { entries, templates: [...templates.values()], openingPaise, openingFine, ...s, closingPaise: balance, closingFine: balanceFine, from, to };
}
