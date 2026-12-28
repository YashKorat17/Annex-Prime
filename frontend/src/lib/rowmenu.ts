// The right-click menu (long-press on a phone) of a row in a list (TableMenu.svelte). A record's row has everything its buttons
// do: View, Edit, Print (this browser's print dialog), Instant Print (AnnexOne Desktop prints the same PDF at once; a rack its
// label), its PDF, and Delete. A product has its QR code and barcode: download either, instant print either, and Print label.
import type { Users } from '@lucide/svelte';
import { Barcode, ClipboardList, Eye, FileDown, Pencil, Phone, Printer, QrCode, Tag, Trash2, Truck, Zap } from '@lucide/svelte';
import { toast } from 'svelte-sonner';
import { go } from './router.svelte';
import { downloadBarcode, downloadQr, getLabelSize, printRackSheets } from './labels';
import { apiLabels, instantApiLabel, instantOff, instantProduct } from './printroute';
import { askPrintOptions } from './printoptions.svelte';
import { downloading } from './waiting.svelte';
import { deleteLock, editLock, hasDeliverySlip, kindPath, printsPDF, type Company, type ERPRecord, type Metal } from './types';

// One choice: it runs, or opens href. disabled: greyed out (a string says why, as its tooltip). separator: a line above it.
export interface MenuChoice { label: string; icon?: typeof Users; run?: () => unknown; href?: string; disabled?: boolean | string; danger?: boolean; separator?: boolean }
// false, null or undefined leave a choice out, so a list can be written with conditions in it.
export type MenuList = (MenuChoice | false | null | undefined)[];

// What a record's menu works with. remove: Delete (it asks first); none: no Delete.
// papers: the record whole and the others its print reads (store.papers), asked for when something prints: a list's rows hold only what
// its table shows.
export interface RecordMenu { company: Company; metal: Metal; writable: boolean; remove?: (r: ERPRecord) => unknown; papers: (r: ERPRecord) => Promise<{ record: ERPRecord; records: ERPRecord[] }> }

const fail = (e: unknown) => { toast.error((e as Error).message); };
// A row's PDF, printed or downloaded: the loader shows from the press, while its papers load too, and the same one asked for
// again meanwhile is not made twice.
const make = (key: string, row: ERPRecord, c: RecordMenu, run: (pdf: typeof import('./pdf'), r: ERPRecord, records: ERPRecord[]) => Promise<unknown>) =>
  downloading(`${key}:${row.id}`, async () => { const [pdf, { record, records }] = await Promise.all([import('./pdf'), c.papers(row)]); return run(pdf, record, records); }, 'PDF').catch(fail);
export const recordHref = (r: ERPRecord) => `/${kindPath(r.kind)}/${r.id}`;

/** Print: a document's PDF, a rack's label, else the record's own page, in this browser's print dialog. */
export async function printRow(row: ERPRecord, c: RecordMenu) {
  if (row.kind !== 'racks' && !printsPDF(row)) { go(`${recordHref(row)}?print=1`); return; }
  await make('print', row, c, (pdf, r, records) => r.kind === 'racks' ? printRackSheets([r], records) : pdf.printRecordPDF(r, c.company, records, c.metal));
}

/** Instant Print on AnnexOne Desktop: a product's QR or barcode label, else the record's PDF (a rack: its label). A customer's
 * or employee's statement asks its page in the Instant Print window first; closing it prints nothing. */
export async function instantRow(row: ERPRecord, c: RecordMenu, label: 'qr' | 'barcode' = 'qr') {
  try {
    if (row.kind === 'products') { toast.success(await instantProduct(c.company, row, label)); return; }
    const papers = c.papers(row);
    papers.catch(() => {/* told below, once the window for the page is answered */});
    const options = row.kind === 'customers' || row.kind === 'employees' ? await askPrintOptions(c.company, `Statement · ${row.name}`, row.kind === 'employees' ? 'employee' : 'statement') : undefined;
    if (options === null) return;
    const { record, records } = await papers;
    toast.success(await (await import('./pdf')).instantPrintRecord(record, c.company, records, c.metal, getLabelSize('rack'), options));
  } catch (e) { fail(e); }
}

/** PDF: a document's PDF downloaded, a rack its label. detail: a customer's statement with what is in each bill and payment. */
export const pdfRow = (row: ERPRecord, c: RecordMenu, detail = false) => make(detail ? 'detailed' : 'pdf', row, c, (pdf, r, records) =>
  r.kind === 'racks' ? pdf.exportRackSheetsPDF([r], records, getLabelSize('rack'))
    : detail ? pdf.exportCustomerStatementPDF(r, c.company, records, { detail }, c.metal)
    : pdf.exportRecordPDF(r, c.company, records, c.metal));

/** An order's slip: printed in this browser's print dialog, or downloaded. */
export const slipRow = (row: ERPRecord, c: RecordMenu, download: boolean) => make(download ? 'slip-pdf' : 'slip', row, c, (pdf, r, records) => (download ? pdf.exportOrderSlipPDF : pdf.printOrderSlip)(r, c.company, records));

/** An invoice's or retail bill's delivery slip (Settings → Printing → Delivery slip): printed in this browser's print dialog,
 * downloaded, or sent to AnnexOne Desktop. */
export const deliveryRow = (row: ERPRecord, c: RecordMenu, how: 'print' | 'pdf' | 'instant' = 'print') => make(`delivery-${how}`, row, c, async (pdf, r, records) => {
  if (how === 'instant') toast.success(await pdf.instantDeliverySlip(r, c.company, records));
  else await (how === 'pdf' ? pdf.exportDeliverySlipPDF : pdf.printDeliverySlip)(r, c.company, records);
});

/** What Save & Print, Save & Instant Print, Save & PDF and Save & Delivery slip on an invoice or payment form do once it is saved. */
export type AfterSave = 'print' | 'instant' | 'pdf' | 'slip';
export const afterSave = (r: ERPRecord, c: RecordMenu, after: AfterSave) => after === 'print' ? printRow(r, c) : after === 'instant' ? instantRow(r, c) : after === 'slip' ? deliveryRow(r, c) : pdfRow(r, c);

/** A record's menu; extra choices (Take payment, say) come after Edit. */
export function recordMenu(r: ERPRecord, c: RecordMenu, extra: MenuList = []): MenuList {
  const pdf = printsPDF(r) || ['customers', 'racks'].includes(r.kind);
  const locked = (lock: string, what: string) => c.writable ? lock || false : `Your role cannot ${what}`;
  // Instant Print is greyed out, saying why, while no AnnexOne Desktop computer is online.
  const instant = instantOff() || false;
  const callChoices: MenuList = (r.phones ?? []).map(p => {
    const clean = p.trim();
    const digits = clean.replace(/[^\d+]/g, '');
    if (!digits) return null;
    return {
      label: (r.phones ?? []).length > 1 ? `Call ${clean}` : 'Call',
      icon: Phone,
      href: `tel:${digits}`,
    };
  }).filter(Boolean);
  return [
    { label: 'View', icon: Eye, href: recordHref(r) },
    { label: 'Edit', icon: Pencil, href: `${recordHref(r)}/edit`, disabled: locked(editLock(r), 'edit') },
    ...callChoices,
    ...extra,
    // A product prints its QR code or barcode: as a picture, at once on AnnexOne Desktop, or as labels (its page's Print label window).
    ...(r.kind === 'products'
      ? [{ label: 'Download QR code', icon: QrCode, run: () => downloadQr(r).catch(fail), separator: true }, { label: 'Download barcode', icon: Barcode, run: () => downloadBarcode(r).catch(fail) }, { label: 'Instant print QR code', icon: Zap, run: () => instantRow(r, c), disabled: instant }, { label: 'Instant print barcode', icon: Zap, run: () => instantRow(r, c, 'barcode'), disabled: instant }, { label: 'Generate Barcode', icon: Tag, href: `${recordHref(r)}/generate-code` }]
      : [{ label: r.kind === 'racks' ? 'Print label' : 'Print', icon: Printer, run: () => printRow(r, c), separator: true }, { label: 'Instant Print', icon: Zap, run: () => instantRow(r, c), disabled: instant }]),
    pdf && { label: r.kind === 'racks' ? 'Label PDF' : r.kind === 'customers' || r.kind === 'employees' ? 'Statement PDF' : 'Download PDF', icon: FileDown, run: () => pdfRow(r, c) },
    r.kind === 'customers' && { label: 'Detailed statement PDF', icon: FileDown, run: () => pdfRow(r, c, true) },
    // The company's own labels for this kind (Label APIs), filled fresh from the record.
    ...apiLabels(r).map(l => ({ label: `Print ${l.name}`, icon: Tag, run: () => instantApiLabel(c.company, r, l).then(m => toast.success(m)).catch(fail), disabled: instant })),
    // An order's slip for the party: what to make or send, without prices, with each line's name for them and comment.
    r.kind === 'orders' && { label: 'Print order slip', icon: ClipboardList, run: () => slipRow(r, c, false) },
    r.kind === 'orders' && { label: 'Order slip PDF', icon: FileDown, run: () => slipRow(r, c, true) },
    // An invoice's or retail bill's delivery slip: the goods handed over, as Settings → Printing → Delivery slip sets it.
    hasDeliverySlip(r) && { label: 'Print delivery slip', icon: Truck, run: () => deliveryRow(r, c) },
    hasDeliverySlip(r) && { label: 'Delivery slip PDF', icon: FileDown, run: () => deliveryRow(r, c, 'pdf') },
    c.remove && { label: 'Delete', icon: Trash2, danger: true, separator: true, run: () => c.remove!(r), disabled: locked(deleteLock(r), 'delete') },
  ];
}

/** Delete after a plain confirmation, for lists with no delete dialog of their own. */
export const confirmRemove = (remove: (r: ERPRecord) => Promise<unknown>) => (r: ERPRecord) => {
  if (confirm(`Delete ${r.code || r.name}? It disappears from lists but stays saved, with its history, in the activity log.`)) remove(r).catch(fail);
};
