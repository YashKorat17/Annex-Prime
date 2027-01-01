// The values a print page's layout prints (AnnexOne Desktop's layouts for invoices, payments, works and statements; the API's
// desktopdata.rs names them). Instant Print of a page that names a layout sends these with the job; the API adds the business's own
// and the party's. Weights are grams with 3 decimals and touch a percent with 2, as on product labels; money is rupees.
import { amountInWords } from './pdf';
import { buildCustomerStatement, buildEmployeeStatement, type StatementRange, type WorkRange } from './statement';
import { rateUnits } from './rateunit.svelte';
import { dateLabel, docFine, forPage, gramRateText, gstRows, invoiceTypes, money, moneyRate, owed, pageOfRecord, paymentParts, piecesOf, printOf, samplesMg, settingsOf, shownUnit, statusLabels, unitOf, unitRateText, workLabel, type Company, type ERPRecord, type Line, type Metal } from './types';

const weight = (mg: number) => mg ? (mg / 1000).toFixed(3) : '';
const touch = (bps: number) => bps ? (bps / 100).toFixed(2) : '';
const rupees = (paise: number) => paise ? money(paise) : '';
const grams = (mg: number) => `${(Math.abs(mg) / 1000).toFixed(3)} g`;
const docTitles: Record<string, string> = { sales: 'TAX INVOICE', purchase: 'PURCHASE INVOICE', sales_return: 'SALES RETURN', purchase_return: 'PURCHASE RETURN', retail: 'RETAIL INVOICE' };

// A line's rate in the unit chosen in the rate boxes; a kg's says so, as a layout's weights are grams. A weight line keeps its rate a kg,
// so up to v2.25 it was printed a kg without a word; a rate of pieces has no weight to turn.
function rateOf(l: Line, unit: 'g' | 'kg') {
 if (!l.ratePaise && !l.rateMilli) return '';
 if (l.rateType === 'piece' || l.retailUnit || (l.rateType === 'qty' && !l.netWeightMg && l.pieces)) return moneyRate(l.ratePaise, l.rateMilli);
 const weighed = l.rateType !== 'qty' && l.rateType !== 'retail', per = rateUnits[weighed ? unit : 'g'];
 return `${weighed ? `₹${unitRateText(l.ratePaise, per)}` : gramRateText(per, l.ratePaise, l.rateMilli)}${per === 'kg' ? ' / kg' : ''}`;
}

function titleOf(r: ERPRecord) {
 if (r.kind === 'estimates') return 'ESTIMATE';
 if (r.kind === 'orders') return 'ORDER';
 if (r.kind === 'payments') return r.direction === 'paid' ? 'PAYMENT VOUCHER' : 'PAYMENT RECEIPT';
 if (r.kind === 'works') return 'WORK ENTRY';
 const type = r.kind === 'retail' ? 'retail' : r.type || 'sales';
 if (r.noTax && type === 'sales') return 'SALES INVOICE';
 return docTitles[type] ?? invoiceTypes[type as keyof typeof invoiceTypes] ?? 'INVOICE';
}

const common = (r: ERPRecord) => ({ title: titleOf(r), number: r.code, date: dateLabel(r.date), status: statusLabels[r.status] ?? r.status, copy: 'Original', notes: r.notes });

/** An invoice, retail bill, estimate or order: its lines as a table, its totals and the party's balance before and after. */
export function documentVars(r: ERPRecord, company: Company) {
 const subtotal = r.lines.reduce((t, l) => t + l.amountPaise, 0), tax = r.lines.reduce((t, l) => t + l.taxPaise, 0);
 const gst = gstRows(r.lines, r.igst), part = (prefix: string) => gst.filter(g => g.label.startsWith(prefix)).reduce((t, g) => t + g.paise, 0);
 const total = r.amountPaise || subtotal + tax;
 const unit = unitOf(settingsOf(company), r.metal);
 const totalWeight = weight(r.lines.reduce((t, l) => t + l.weightMg, 0));
 const totalNet = weight(r.lines.reduce((t, l) => t + l.netWeightMg, 0));
 const paid = money(r.paidPaise), due = money(Math.max(0, total - r.paidPaise));
 const balanceBefore = r.balance ? owed(r.balance.beforePaise, money) : '';
 const balanceAfter = r.balance ? owed(r.balance.afterPaise, money) : '';
 const fineBefore = r.balance ? owed(r.balance.beforeFineMg, grams) : '';
 const fineAfter = r.balance ? owed(r.balance.afterFineMg, grams) : '';
 return {
  ...common(r), dueDate: r.dueDate ? dateLabel(r.dueDate) : '', metal: r.metal,
  buyerName: r.name || r.customerName || '', buyerPhone: r.phones?.join(', ') || '', buyerAddress: [r.address, r.city, r.state].filter(Boolean).join(', '), buyerGstin: r.gstin || '',
  lines: r.lines.map((l, i) => ({ no: String(i + 1), description: l.label || l.description, hsn: l.hsn, touch: touch(l.touchBps), weight: weight(l.weightMg), bagWeight: weight(l.bagWeightMg), less: weight(l.bagWeightMg + samplesMg(l, true)), netWeight: weight(l.netWeightMg), net: weight(l.netWeightMg),
   wastage: touch(l.wastageBps), fine: weight(l.fineMg), pieces: l.pieces ? String(l.pieces) : '', rate: rateOf(l, unit), amount: rupees(l.amountPaise), tax: rupees(l.taxPaise), rack: l.rackName })),
  totalWeight, totalNet, totalFine: weight(docFine(r)), totalPieces: piecesOf(r.lines) ? String(piecesOf(r.lines)) : '',
  subtotal: money(subtotal), discount: rupees(r.discountPaise), taxTotal: rupees(tax), tax: rupees(tax), cgst: rupees(part('CGST')), sgst: rupees(part('SGST')), igst: rupees(part('IGST')),
  total: money(total), totalWords: amountInWords(total), paid, due,
  balanceBefore, balanceAfter, fineBefore, fineAfter,
  openingBalance: balanceBefore, closingBalance: balanceAfter, openingFine: fineBefore, closingFine: fineAfter,
  // The terms of the bill's own print page (Settings → Printing), else General's.
  terms: printOf(forPage(company, pageOfRecord(r))).terms ?? '',
 };
}

/** A payment: each part (cash, fine, fine cut) and the balance after it. */
export function paymentVars(r: ERPRecord) {
 const received = r.direction === 'received' ? money(r.amountPaise) : '';
 const paid = r.direction === 'paid' ? money(r.amountPaise) : '';
 const balanceBefore = r.balance ? owed(r.balance.beforePaise, money) : '';
 const balanceAfter = r.balance ? owed(r.balance.afterPaise, money) : '';
 const fineBefore = r.balance ? owed(r.balance.beforeFineMg, grams) : '';
 const fineAfter = r.balance ? owed(r.balance.afterFineMg, grams) : '';
 return {
  ...common(r), direction: r.direction === 'paid' ? 'Paid' : 'Received', amount: money(r.amountPaise), amountWords: amountInWords(r.amountPaise), method: r.method,
  received, paid, fine: weight(r.fineMg), cutFine: weight(r.cutFineMg), cutAmount: rupees(r.cutPaise),
  parts: paymentParts(r, rateUnits[shownUnit()]).map(p => ({ kind: p.label, detail: p.short, value: p.value })),
  balanceBefore, balanceAfter, fineBefore, fineAfter,
 };
}

/** A rack: its code, name, group, location, capacity, current weight, pieces and touch range. Its products (the label's
 * products table: name, code, QR code, group, touch, weight, pieces) the API fills from the rack (desktopdata.rs), so they are
 * not sent here and the server's stay. */
export function rackVars(r: ERPRecord) {
 const items = r.rackItems ?? [];
 const totalMg = items.reduce((s, x) => s + (x.weightMg || 0), 0);
 const pcs = piecesOf(items);
 const touches = items.map(x => x.touchBps).filter(t => t > 0);
 const low = touches.length ? Math.min(...touches) : 0, high = touches.length ? Math.max(...touches) : 0;
 return {
  name: r.name, code: r.code, qrCode: r.qrCode || r.code, group: r.group || '', location: r.group || r.address || '', metal: r.metal,
  capacity: weight(r.weightMg), totalWeight: weight(totalMg), weight: weight(totalMg), pieces: pcs ? String(pcs) : '', count: items.length ? String(items.length) : '',
  touchRange: high > low ? `${touch(low)} – ${touch(high)}` : touch(low), notes: r.notes,
 };
}

/** A work: its weights, pieces, amount and the products the employee took. */
export function workVars(r: ERPRecord, company: Company, records: ERPRecord[]) {
 return {
  ...common(r), work: workLabel(r, company), weight: weight(r.weightMg), returnWeight: weight(r.returnMg ?? 0), netWeight: weight(r.netMg ?? 0),
  pieces: r.pieceRows?.length ? String(r.pieceRows.reduce((t, p) => t + (p.pieces || 0), 0)) : '', amount: money(r.amountPaise),
  items: (r.workItems ?? []).map(i => ({ name: i.name || records.find(p => p.id === i.productId)?.name || '', weight: weight(i.weightMg ?? 0), touch: touch(i.touchBps) })),
 };
}

/** A customer's statement for a period: every bill and payment with the running balance. */
export function customerStatementVars(customer: ERPRecord, records: ERPRecord[], range: StatementRange = {}, metal: Metal = 'Gold') {
 const s = buildCustomerStatement(customer.id, records, range, metal);
 const opening = owed(s.openingPaise, money), closing = owed(s.closingPaise, money);
 const fineOpening = owed(s.openingFine, grams), fineClosing = owed(s.closingFine, grams);
 return {
  from: s.from ? dateLabel(s.from) : '', to: s.to ? dateLabel(s.to) : '', opening, closing,
  openingBalance: opening, closingBalance: closing,
  fineOpening, fineClosing, openingFine: fineOpening, closingFine: fineClosing,
  entries: s.entries.map(e => ({ date: dateLabel(e.date), reference: e.reference, description: e.description, debit: rupees(e.debitPaise), credit: rupees(e.creditPaise), fine: weight(e.fineMg), balance: owed(e.balancePaise, money) })),
 };
}

/** An employee's statement: works and payments with the running balance. */
export function employeeStatementVars(employee: ERPRecord, records: ERPRecord[], company: Company, range: WorkRange = {}) {
 const s = buildEmployeeStatement(employee, records, company, range);
 const opening = owed(s.openingPaise, money), closing = owed(s.closingPaise, money);
 return {
  from: s.from ? dateLabel(s.from) : '', to: s.to ? dateLabel(s.to) : '', opening, closing,
  openingBalance: opening, closingBalance: closing,
  openingFine: owed(s.openingFine, grams), closingFine: owed(s.closingFine, grams), paidFine: grams(s.paidFineMg),
  workTotal: money(s.workPaise), paidTotal: money(s.paidPaise),
  entries: s.entries.map(e => ({ date: dateLabel(e.date), reference: e.reference, description: [e.title, e.name].filter(Boolean).join(' · '), weight: weight(e.kind === 'wage' ? -e.fineMg : e.weightMg), pieces: e.pieces ? String(e.pieces) : '',
   work: e.kind === 'work' ? rupees(e.workPaise) : '', paid: e.kind === 'wage' ? rupees(e.paidPaise) : '', balance: owed(e.balancePaise, money) })),
 };
}

/** The values for any record that prints on a page. */
export async function recordVars(r: ERPRecord, company: Company, records: ERPRecord[], metal: Metal = 'Gold'): Promise<Record<string, unknown>> {
 if (r.kind === 'customers') return customerStatementVars(r, records, {}, metal);
 if (r.kind === 'employees') return employeeStatementVars(r, records, company);
 if (r.kind === 'payments') return paymentVars(r);
 if (r.kind === 'works') return workVars(r, company, records);
 if (r.kind === 'racks') return rackVars(r);
 return documentVars(r, company);
}
