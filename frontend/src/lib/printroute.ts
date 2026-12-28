// Print opens this browser's print dialog with the PDF the app builds, always. Instant Print sends that very PDF to AnnexOne
// Printing on the company's printing computer, which prints it at once, on the computer and printer Settings → Printing & I/O
// Devices names for the kind of document; products print their QR or barcode label there instead (Settings → Printing → Products).
import type { jsPDF } from 'jspdf';
import { hasFeature, pageOfRecord, pagePrintOf, printDocOf, printRoutesOf, productBarcodeLayout, type ApiLabel, type Company, type ERPRecord, type PrintPage, type PrintingDevice, type Stock } from './types.ts';
import { printing } from './printready.svelte.ts';
import { desktop } from './desktop.ts';
import { savePDF } from './waiting.svelte.ts';
import type { PrintJobPayload } from './types.ts';

export interface Printable { document: jsPDF; filename: string }

/** Why Instant Print is off, or '' when it is on: the plan has AnnexOne Desktop and its Instant Print, a computer is set up with it,
 * and at least one of them is signed in and online now. Read inside a component it follows each computer coming online or going offline. */
export function instantOff(devices: PrintingDevice[] | null | undefined = printing.devices): string {
  if (!hasFeature('printing')) return 'AnnexOne Desktop is not in your plan';
  if (!hasFeature('instant')) return 'Instant Print is not in your plan';
  const list = devices ?? [];
  if (!list.length) return 'No computer is set up with AnnexOne Desktop (Settings → Printing & I/O Devices)';
  if (!list.some(d => d.connected && d.online)) return 'No AnnexOne Desktop computer is online';
  return '';
}

/** Refuses Instant Print while no AnnexOne Desktop computer is online, so a shortcut or a menu cannot send a job nowhere. */
function instantReady() {
  const off = instantOff();
  if (off) throw new Error(`Instant Print is off: ${off}.`);
}

/** Prints a PDF through a hidden frame, so Print and PDF follow the same print settings. Browsers that cannot show PDFs (most
 * phones) download it instead; one that blocks printing the frame opens it in a tab. */
export function printInBrowser(doc: jsPDF, filename: string) {
  if (navigator.pdfViewerEnabled === false) { savePDF(doc, filename); return; }
  const url = URL.createObjectURL(doc.output('blob'));
  const frame = Object.assign(document.createElement('iframe'), { title: 'Print', src: url });
  frame.style.cssText = 'position:fixed;width:0;height:0;border:0;visibility:hidden';
  frame.onload = () => {
    try { frame.contentWindow!.focus(); frame.contentWindow!.print(); } catch { window.open(url, '_blank', 'noopener'); }
    setTimeout(() => { frame.remove(); URL.revokeObjectURL(url); }, 60000);
  };
  document.body.append(frame);
}

/** Print: the PDF in this browser's print dialog. */
export async function printDocument(build: () => Promise<Printable>) {
  const { document, filename } = await build();
  printInBrowser(document, filename);
}

// Where Instant Print sends a kind of document: its print page's own computer and printer (Settings → Printing), else the
// document's route (Settings → Printing & I/O Devices).
const target = (company: Company, kind: string, page: PrintPage | '' = '') => {
  const own = pagePrintOf(company, page);
  const route = own.deviceId ? { deviceId: own.deviceId, printer: own.printer ?? '' } : printRoutesOf(company)[printDocOf(kind)];
  return { deviceId: route.deviceId || undefined, printer: route.printer || undefined, autoPrint: true };
};

/** The PDF's own sheet (in mm, as every PDF here is made), the way it lies: a landscape bill (two copies side by side, or
 * landscape chosen under Settings → Printing) prints landscape on the paper, not shrunk onto a portrait page. A label (short
 * side under 105 mm, an A6) is sent as it is: its media is that shape, so it never turns. */
export function pageOf(doc: jsPDF) {
  const w = doc.internal.pageSize.getWidth(), h = doc.internal.pageSize.getHeight();
  const margins = { top: 0, right: 0, bottom: 0, left: 0 };
  if (Math.min(w, h) < 105) return { width: w, height: h, orientation: 'portrait', margins };
  return { width: Math.min(w, h), height: Math.max(w, h), orientation: w > h ? 'landscape' : 'portrait', margins };
}

/** Sends an Instant Print job. Inside AnnexOne Desktop, a job for this very computer (or one no computer is named for) goes
 * straight to the app beside the page and prints at once, never round the server: a PDF as it is, a layout once the server has
 * filled it with the record's values (local: nothing is stored or sent to a computer). Anywhere else the server sends it on. */
async function send(job: PrintJobPayload): Promise<string> {
  const { submitPrintJob } = await import('./api.ts');
  if (desktop?.call && desktop.deviceId && (!job.deviceId || job.deviceId === desktop.deviceId)) {
    const ready = job.type === 'pdf' ? job : { ...(await submitPrintJob({ ...job, local: true })).data, printer: job.printer };
    return (await desktop.call('print', { job: ready })).message || 'Printing on this computer';
  }
  return (await submitPrintJob(job)).message;
}

/** Instant Print: AnnexOne Desktop prints the PDF at once, at the PDF's own page size and orientation, copies times (1 to
 * 99; none: as many as the record's print page says, else once); the answer says where it went. A page that names a layout
 * AnnexOne Desktop made (Settings → Printing) prints with it instead, filled with vars. */
export async function instantPrint(company: Company, record: ERPRecord, build: () => Promise<Printable>, title = record.code || record.name || 'Print', copies?: number, vars?: () => Promise<Record<string, unknown>>): Promise<string> {
  instantReady();
  const page = company.print?.page || pageOfRecord(record), own = pagePrintOf(company, page), times = copies ?? (own.prints || 1);
  if (own.layoutId && vars) return send({ ...target(company, record.kind, page), layoutId: own.layoutId, record: { kind: record.kind, id: record.id }, data: await vars(), title, copies: times });
  const { document } = await build();
  return send({ ...target(company, record.kind, page), type: 'pdf', base64: document.output('datauristring'), page: pageOf(document), title, copies: times });
}

/** Instant print QR code or barcode: the product's label at once on AnnexOne Desktop; the API fills it from the product. The QR
 * label prints with the layout Settings → Printing → Products names, else the company's own layout for products, else the
 * built-in 50 × 25 mm QR label; the barcode label with the built-in 50 × 25 mm barcode label. Either prints on that page's
 * computer and printer (else the Labels route), as many times as the page says. */
export async function instantProduct(company: Company, product: ERPRecord, label: 'qr' | 'barcode' = 'qr', stock?: Stock): Promise<string> {
  instantReady();
  const own = pagePrintOf(company, 'products');
  const layout = label === 'barcode' ? { layoutId: productBarcodeLayout } : own.layoutId ? { layoutId: own.layoutId } : { layoutType: 'product' };
  const data = stock ? {
    touch: stock.touchBps ? (stock.touchBps / 100).toFixed(2) : '',
    stockWeight: (stock.weightMg / 1000).toFixed(3),
    // One stock's label: its weight is the stock's, not the product's whole.
    grossWeight: (stock.weightMg / 1000).toFixed(3), netWeight: (stock.weightMg / 1000).toFixed(3),
    ...(stock.pieces ? { pieces: String(stock.pieces) } : {}),
  } : undefined;
  const suffix = stock?.touchBps ? ` · ${(stock.touchBps / 100).toFixed(2)}%` : '';
  return send({ ...target(company, 'products', 'products'), ...layout, record: { kind: 'products', id: product.id }, ...(data ? { data } : {}), title: `${label === 'barcode' ? 'Barcode' : 'QR code'} · ${product.name}${suffix}`, copies: own.prints || 1 });
}

/** The layouts made on the company's own APIs (Label APIs) that print this kind of record. */
export const apiLabels = (r: ERPRecord) => printing.labels.filter(l => l.kind === r.kind);

/** Prints a record by such a layout at once: the API is read for the record as the job is made, so the label has what AnnexOne
 * holds at that moment (a bill with its customer, say). A label goes where labels go, a sheet where its kind does. */
export async function instantApiLabel(company: Company, r: ERPRecord, l: ApiLabel): Promise<string> {
  instantReady();
  return send({ ...target(company, l.paper === 'label' ? 'products' : r.kind), layoutId: l.id, record: { kind: r.kind, id: r.id }, title: `${l.name} · ${r.code || r.name}`, copies: 1 });
}

/** Instant Print of a product label drawn from a layout AnnexOne Desktop made (Generate barcodes): the API fills the product's own
 * values, and data (the label's weights, touch and code) goes over them. */
export async function instantLayoutLabel(company: Company, productId: string, layoutId: string, data: Record<string, string>, copies: number, title: string): Promise<string> {
  instantReady();
  return send({ ...target(company, 'products'), layoutId, record: { kind: 'products', id: productId }, data, title, copies: Math.max(1, Math.min(99, copies)) });
}
