// Print, as the company set it up under Settings → Printing & I/O Devices. With "AnnexPrime Printing" chosen, an invoice, payment
// or statement goes to the company's printing computer: with its print structure (a layout made in AnnexPrime Printing) when one
// is chosen, else as the very PDF this app builds and shows, which the app there prints as it is. With "This browser" (or a
// document of another kind), the browser's print dialog prints the PDF.
import type { jsPDF } from 'jspdf';
import { printDocOf, printRoutesOf, type Company, type ERPRecord, type Metal, type PrintDoc } from './types.ts';
import { buildCustomerStatement, buildEmployeeStatement, statementMoney, type StatementRange } from './statement.ts';

export interface Printable { document: jsPDF; filename: string }

export interface PrintRequest {
  company: Company;
  /** The record printed: its kind picks the document (invoice, payment or statement) and a layout is filled from it. */
  record: ERPRecord;
  /** Builds the PDF the app shows, for the browser or to send as it is. */
  build: () => Promise<Printable>;
  /** Variables a layout gets on top of the record's (a statement's period and lines). */
  data?: () => Record<string, unknown>;
  title?: string;
}

/** Where a print went: 'app' (with a layout or the PDF) or 'browser'; message says so. */
export interface PrintResult { via: 'app' | 'browser'; message: string }

const noComputer = /No computer is signed in|signed out of AnnexPrime Printing|is offline/;

/** Prints a PDF through a hidden frame, so Print and PDF follow the same print settings. Browsers that cannot show PDFs (most
 * phones) download it instead; one that blocks printing the frame opens it in a tab. */
export function printInBrowser(doc: jsPDF, filename: string) {
  if (navigator.pdfViewerEnabled === false) { doc.save(filename); return; }
  const url = URL.createObjectURL(doc.output('blob'));
  const frame = Object.assign(document.createElement('iframe'), { title: 'Print', src: url });
  frame.style.cssText = 'position:fixed;width:0;height:0;border:0;visibility:hidden';
  frame.onload = () => {
    try { frame.contentWindow!.focus(); frame.contentWindow!.print(); } catch { window.open(url, '_blank', 'noopener'); }
    setTimeout(() => { frame.remove(); URL.revokeObjectURL(url); }, 60000);
  };
  document.body.append(frame);
}

/** The document a record prints as on AnnexPrime Printing, or null when Print stays in this browser. */
export function appDoc(company: Company, kind: string): PrintDoc | null {
  const doc = printDocOf(kind);
  return doc && printRoutesOf(company).via === 'app' ? doc : null;
}

export async function printDocument(req: PrintRequest): Promise<PrintResult> {
  const doc = appDoc(req.company, req.record.kind);
  if (!doc) {
    const { document, filename } = await req.build();
    printInBrowser(document, filename);
    return { via: 'browser', message: '' };
  }
  const { submitPrintJob } = await import('./api.ts');
  const route = printRoutesOf(req.company)[doc];
  const target = { deviceId: route.deviceId || undefined, printer: route.printer || undefined, autoPrint: true };
  const title = req.title || req.record.code || req.record.name || 'Print';
  try {
    if (route.layoutId) {
      // 'default': the type's default layout, the one starred in AnnexPrime Printing's Layouts page.
      const layout = route.layoutId === 'default' ? { layoutType: req.record.kind === 'retail' ? 'retail' : doc } : { layoutId: route.layoutId };
      try {
        const reply = await submitPrintJob({ ...target, ...layout, record: { kind: req.record.kind, id: req.record.id }, data: req.data?.(), title });
        return { via: 'app', message: reply.message };
      } catch (err) {
        // A layout made for invoices does not print a retail bill (and the other way round): that one goes as its PDF.
        if (!/layout cannot print/.test((err as Error).message)) throw err;
      }
    }
    const { document } = await req.build();
    const reply = await submitPrintJob({ ...target, type: 'pdf', base64: document.output('datauristring'), title });
    return { via: 'app', message: reply.message };
  } catch (err) {
    // No computer to print on: the browser prints it, so Print always prints.
    if (!noComputer.test((err as Error).message)) throw err;
    const { document, filename } = await req.build();
    printInBrowser(document, filename);
    return { via: 'browser', message: `${(err as Error).message} Printing here instead.` };
  }
}

const day = (value: string) => value ? new Intl.DateTimeFormat('en-IN', { day: 'numeric', month: 'short', year: 'numeric' }).format(new Date(`${value.slice(0, 10)}T12:00:00Z`)) : '';
const owed = (paise: number) => paise > 0 ? `${statementMoney(paise)} Dr` : paise < 0 ? `${statementMoney(-paise)} Cr` : '';
const fineText = (mg: number) => mg ? `${(Math.abs(mg) / 1000).toFixed(3)}${mg > 0 ? ' Dr' : ' Cr'}` : '';
const period = (from: string, to: string, empty: string) => `${from ? day(from) : empty} to ${to ? day(to) : 'today'}`;

/** A statement layout's variables for a customer's statement (the same figures as its PDF). */
export function customerStatementData(customer: ERPRecord, records: ERPRecord[], range: StatementRange, metal: Metal): Record<string, unknown> {
  const s = buildCustomerStatement(customer.id, records, range, metal);
  return {
    title: 'Customer Statement', metal, period: period(s.from, s.to, 'the beginning'),
    opening: owed(s.openingPaise), debits: statementMoney(s.debitPaise), credits: statementMoney(s.creditPaise), closing: owed(s.closingPaise),
    openingFine: fineText(s.openingFine), closingFine: fineText(s.closingFine),
    entries: s.entries.map(e => ({ date: day(e.date), reference: e.reference, description: e.description, fine: e.fineMg ? (e.fineMg / 1000).toFixed(3) : '', debit: e.debitPaise ? statementMoney(e.debitPaise) : '', credit: e.creditPaise ? statementMoney(e.creditPaise) : '', balance: owed(e.balancePaise) })),
    notes: 'Dr: payable by the customer; Cr: owed to the customer.',
  };
}

/** A statement layout's variables for an employee's statement: works are credits (owed to them), work payments debits. */
export function employeeStatementData(employee: ERPRecord, records: ERPRecord[], company: Company, range: StatementRange): Record<string, unknown> {
  const s = buildEmployeeStatement(employee, records, company, range);
  return {
    title: 'Employee Statement', period: period(s.from, s.to, 'the last settlement'),
    opening: owed(s.openingPaise), debits: statementMoney(s.paidPaise), credits: statementMoney(s.workPaise), closing: owed(s.closingPaise),
    entries: s.entries.map(e => ({ date: day(e.date), reference: e.reference, description: `${e.title}${e.name ? ` · ${e.name}` : ''}${e.open ? ' (unfinished)' : ''}`, fine: '', debit: e.paidPaise ? statementMoney(e.paidPaise) : '', credit: e.workPaise ? statementMoney(e.workPaise) : '', balance: owed(e.balancePaise) })),
    notes: 'Cr: owed to the employee; Dr: an advance, payable by the employee.',
  };
}
