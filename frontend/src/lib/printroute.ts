// Print opens this browser's print dialog with the PDF the app builds, always. Instant Print sends that very PDF to AnnexOne
// Printing on the company's printing computer, which prints it at once, on the computer and printer Settings → Printing & I/O
// Devices names for the kind of document; products print their tag or barcode label there instead (the API's two layouts).
import type { jsPDF } from 'jspdf';
import { hasFeature, printDocOf, printRoutesOf, productLabels, type Company, type ERPRecord, type PrintingDevice } from './types.ts';

export interface Printable { document: jsPDF; filename: string }

/** Returns true if AnnexOne Printing application is configured/ready:
 * plan must include 'printing', and either a device route is set or a printing device is connected. */
export function isPrintingAppSet(company: Company | null | undefined, devices?: PrintingDevice[] | null): boolean {
  if (!hasFeature('printing')) return false;
  if (devices && devices.length > 0 && devices.some(d => d.connected || d.online || d.isDefault)) return true;
  if (company?.printRoutes) {
    const routes = company.printRoutes;
    if (routes.invoice?.deviceId || routes.payment?.deviceId || routes.statement?.deviceId || routes.label?.deviceId) return true;
  }
  if (devices && devices.length > 0) return true;
  return false;
}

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

/** Print: the PDF in this browser's print dialog. */
export async function printDocument(build: () => Promise<Printable>) {
  const { document, filename } = await build();
  printInBrowser(document, filename);
}

const target = (company: Company, kind: string) => {
  const route = printRoutesOf(company)[printDocOf(kind)];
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

/** Instant Print: AnnexOne Printing prints the PDF at once, at the PDF's own page size and orientation, copies times (1 to
 * 99); the answer says where it went. */
export async function instantPrint(company: Company, record: ERPRecord, build: () => Promise<Printable>, title = record.code || record.name || 'Print', copies = 1): Promise<string> {
  const [{ submitPrintJob }, { document }] = await Promise.all([import('./api.ts'), build()]);
  return (await submitPrintJob({ ...target(company, record.kind), type: 'pdf', base64: document.output('datauristring'), page: pageOf(document), title, copies })).message;
}

/** Instant Print of a product's tag or barcode (50 × 25 mm): the API fills the label from the product. */
export async function instantLabel(company: Company, product: ERPRecord, label: keyof typeof productLabels): Promise<string> {
  const { submitPrintJob } = await import('./api.ts');
  return (await submitPrintJob({ ...target(company, 'products'), layoutId: productLabels[label], record: { kind: 'products', id: product.id }, title: `${label === 'tag' ? 'Tag' : 'Barcode'} · ${product.name}` })).message;
}
