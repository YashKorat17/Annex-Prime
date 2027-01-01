import { preparing, savePDF } from './waiting.svelte';
import { jsPDF } from 'jspdf';
import { autoTable, type CellHookData, type CellInput, type Color, type UserOptions } from 'jspdf-autotable';
import { drawQr as drawQR, pdfCodeLook } from './codes';
import { rateMilliOf, bagIn, type WeightUnit, wageNote, wageWeight, forPage, forPDF, logoOf, pageOfRecord, billPaid, retailPaid, samplesMg, statementSheet, priorityLabels, shortShare, textScale, viewRange, type Priority, fineByMetal, fineOf, fullRackLabel, isImitation, settingsOf, gstRows, lineStyle, printOf, landscapeOf, sheetOf, partsOf, retailLabour, retailRate, weightNumber, unitOf, weightIn, unitRateText, gramRatePaise, retailRateMilli, cutKgPaise, workCell, workDetail, workTypeOf, workLabel, marginTotals, marginLineCost, marginQtyText, marginRateUnit, printAccents, today, blankRecord, withPrintOptions, upiLink, type CodeLook, type Company, type ERPRecord, type LabelSize, type Marginer, type Metal, type PrintOptions, type PrintPage, type Settlement, type WorkField } from './types.ts';
import { buildCustomerStatement, buildEmployeeStatement, buildMetalStatement, statementLines, statementParts, type StatementRange } from './statement.ts';
import { printDocument, instantPrint, type Printable } from './printroute.ts';
import { byNeed, lowNeed, lowTree, needWords, type LowGroup, type LowRow } from './lowstock.ts';
import { loadReorder, type ReorderItem, type ReorderPlan } from './ai.ts';
import { fitOf, logoBox, logoRegion, type Fit } from './logofit.ts';
import { gstOf } from './industry.ts';
import { rateUnits } from './rateunit.svelte';

/** The PDF fonts: each TrueType file as a binary string (what the app loads) or as base64 (what a QA script may pass). */
export interface PDFFonts { regular: string; semibold: string }
let fontPromise: Promise<PDFFonts> | undefined;

// Formatters are made once: a statement formats thousands of figures, and making a formatter costs far more than using one.
const amountFormat = new Intl.NumberFormat('en-IN', { minimumFractionDigits: 2, maximumFractionDigits: 2 });
const rateFormat = new Intl.NumberFormat('en-IN', { minimumFractionDigits: 3, maximumFractionDigits: 3 });
const dateFormat = new Intl.DateTimeFormat('en-IN', { day: '2-digit', month: 'short', year: 'numeric', timeZone: 'Asia/Kolkata' });
const dateTimeFormat = new Intl.DateTimeFormat('en-IN', { day: '2-digit', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit', hour12: true, timeZone: 'Asia/Kolkata' });
const pctFormat = new Intl.NumberFormat('en-IN', { maximumFractionDigits: 2 });
const countFormat = new Intl.NumberFormat('en-IN');
const todayFormat = new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Kolkata', year: 'numeric', month: '2-digit', day: '2-digit' });
export const safeText = (value: unknown) => String(value ?? '').replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/g, '').replace(/[‑‒–—]/g, '-');
const amount = (paise: number) => amountFormat.format(paise / 100);
const date = (value: string) => value ? dateFormat.format(new Date(`${value.slice(0, 10)}T12:00:00Z`)) : '-';
const dateTime = (value?: string) => { if (!value) return ''; const d = new Date(value); return Number.isNaN(d.getTime()) ? '' : safeText(dateTimeFormat.format(d)); };
// Weights follow the company's decimals (Settings), like the app.
const weight = weightNumber;
const signedWeight = (mg: number) => mg ? `${mg > 0 ? '+' : '-'}${weight(Math.abs(mg))}` : '-';
const pct = (bps: number) => `${pctFormat.format(bps / 100)}%`;
// A line's bags as they were weighed: one row each, its number of bags and the weight of one bag ("2 x 0.050"), so a bill
// shows the bags themselves rather than only their total weight. A line saved with a count but no rows prints its total.
// v1.89: a bag's weight prints with all its decimals (bagIn), however few the metal's other weights show.
const bagRows = (l: ERPRecord['lines'][number], unit: WeightUnit) => {
  const rows = (l.bags ?? []).filter(b => b.count > 0);
  return rows.length ? rows.map(b => `${b.count} x ${bagIn(b.bagWeightMg, unit)}`).join('\n') : l.bagCount ? `${l.bagCount} / ${bagIn(l.bagWeightMg, unit)}` : '-';
};
// A sample for touch taken off the bill's weight (Before Remove) is told under the product, so weight, bags and net add up on paper.
const sampleRow = (l: ERPRecord['lines'][number]) => samplesMg(l, true) ? `\nTouch sample ${weight(samplesMg(l, true))} g` : '';
const fileName = (name: string) => `AnnexOne-${name.replace(/[^a-zA-Z0-9_-]+/g, '-').replace(/-+/g, '-').slice(0, 100)}.pdf`;
const businessToday = () => todayFormat.format(new Date());
const plural = (n: number, word: string) => `${countFormat.format(n)} ${word}${n === 1 ? '' : 's'}`;
// Dr: the party owes us; Cr: we owe them.
const owedText = (v: number, format: (n: number) => string) => v > 0 ? `${format(v)} Dr` : v < 0 ? `${format(-v)} Cr` : 'Nil';
// An amount in words, the Indian way (lakh, crore): "Rupees One Lakh Twenty Thousand Five Hundred and Fifty Paise Only".
const ones = ['', 'One', 'Two', 'Three', 'Four', 'Five', 'Six', 'Seven', 'Eight', 'Nine', 'Ten', 'Eleven', 'Twelve', 'Thirteen', 'Fourteen', 'Fifteen', 'Sixteen', 'Seventeen', 'Eighteen', 'Nineteen'];
const tens = ['', '', 'Twenty', 'Thirty', 'Forty', 'Fifty', 'Sixty', 'Seventy', 'Eighty', 'Ninety'];
const below100 = (n: number) => n < 20 ? ones[n] : `${tens[Math.floor(n / 10)]}${n % 10 ? ` ${ones[n % 10]}` : ''}`;
const below1000 = (n: number) => [n >= 100 ? `${ones[Math.floor(n / 100)]} Hundred` : '', below100(n % 100)].filter(Boolean).join(' ');
function indianWords(n: number): string {
  if (n === 0) return 'Zero';
  const parts: string[] = [];
  const crore = Math.floor(n / 1e7), lakh = Math.floor(n / 1e5) % 100, thousand = Math.floor(n / 1000) % 100, rest = n % 1000;
  if (crore) parts.push(`${crore >= 1000 ? indianWords(crore) : below1000(crore)} Crore`);
  if (lakh) parts.push(`${below100(lakh)} Lakh`);
  if (thousand) parts.push(`${below100(thousand)} Thousand`);
  if (rest) parts.push(below1000(rest));
  return parts.join(' ');
}
export const amountInWords = (paise: number) => { const p = Math.abs(Math.round(paise)), r = Math.floor(p / 100), q = p % 100; return `${paise < 0 ? 'Minus ' : ''}Rupees ${indianWords(r)}${q ? ` and ${below100(q)} Paise` : ''} Only`; };
// A work field in a PDF: figures without signs, as in the other tables, and INR for the rupee.
// Rates by weight read per the unit chosen in the rate boxes (rateunit.svelte.ts), which the head or the rate itself names.
// A rate that was typed prints whole to its third decimal (4.252), so that it and the amount beside it agree.
const rateAmount = (paise = 0, milli = 0) => { const m = rateMilliOf(paise, milli); return m % 10 ? rateFormat.format(m / 1000) : amount(m / 10); };
const gramRate = (paise = 0, milli = 0) => rateUnits.g === 'kg' ? amount(gramRatePaise('kg', paise, milli)) : rateAmount(paise, milli);
// What a gram of a retail line costs is worked out from the fine rate, not typed: by the gram it keeps two decimals.
const retailGram = (l: ERPRecord['lines'][number]) => amount(gramRatePaise(rateUnits.g, retailRate(l), retailRateMilli(l)));
const workShow = { date, grams: weight, rupees: rateAmount, rate: gramRate };
// A work's figures in one line (a statement's particulars): with their units, as the line has no column heads.
const workLine = { date, grams: (mg: number) => `${weight(mg)} g`, rupees: (paise: number, milli?: number) => `${rateAmount(paise, milli)} INR`, rate: (paise: number, milli?: number) => `${gramRate(paise, milli)} INR${rateUnits.g === 'kg' ? ' / kg' : ''}` };
const workHead = (f: WorkField) => safeText(f.unit ? `${f.label} (${f.unit.replace('₹ / g', `₹ / ${rateUnits.g}`).replace('₹', 'INR')})` : f.type === 'rupees' ? `${f.label} (INR)` : f.label);

// The fonts are fetched once per page load and kept as the files' bytes: jsPDF reads a TrueType file as it is, where base64 (as
// before) was decoded again for every document.
export function loadFonts(): Promise<PDFFonts> {
  if (!fontPromise) fontPromise = Promise.all(['Inter-Regular.ttf', 'Inter-SemiBold.ttf'].map(async file => {
    const response = await fetch(`/fonts/${file}`);
    if (!response.ok) throw new Error('PDF font could not be loaded. Refresh the page and try again.');
    const bytes = new Uint8Array(await response.arrayBuffer());
    let binary = '';
    for (let i = 0; i < bytes.length; i += 8192) binary += String.fromCharCode(...bytes.subarray(i, i + 8192));
    return binary;
  })).then(([regular, semibold]) => ({ regular, semibold })).catch(error => { fontPromise = undefined; throw error; });
  return fontPromise;
}

/** Loads the PDF fonts ahead (the app calls this a little after it opens), so the first PDF or print does not wait for them. */
export const warmPDF = () => loadFonts().then(() => undefined, () => undefined);

export function withFonts(doc: jsPDF, face: PDFFonts) {
  doc.addFileToVFS('Inter-Regular.ttf', face.regular);
  doc.addFont('Inter-Regular.ttf', 'Inter', 'normal');
  doc.addFileToVFS('Inter-SemiBold.ttf', face.semibold);
  doc.addFont('Inter-SemiBold.ttf', 'Inter', 'bold');
  doc.setFont('Inter', 'normal');
  return doc;
}

/** An image ready for jsPDF: JPEG bytes, which it embeds as they are, with their size in pixels and a name that lets every page
 * and copy of a document reuse one embedded copy. */
export interface PDFImage { data: Uint8Array; width: number; height: number; alias: string }
const images = new Map<string, Promise<PDFImage | null>>();
// An uploaded image (the signature, the logo), fetched once per page load and made small: at most 800 pixels across, as a JPEG on
// white. Uploads are photos of up to 1600 pixels; drawn a few centimetres wide, the extra pixels only made every PDF slower to build,
// bigger, and slower to open and print. A missing one prints without it: a blank line to sign on, no logo. fit (the logo) cuts
// out the part that prints, as Settings → Business frames it (logofit.ts), white where the box reaches past the image.
export function imageData(id: string | undefined, fit?: Fit): Promise<PDFImage | null> {
  if (!id || typeof window === 'undefined') return Promise.resolve(null);
  const key = fit ? `${id}|${fit.shape}|${fit.zoom}|${fit.x}|${fit.y}` : id;
  let loading = images.get(key);
  if (!loading) {
    loading = (async () => {
      try {
        const response = await fetch(`/api/images/${id}`, { credentials: 'same-origin' });
        if (!response.ok) return null;
        const bitmap = await createImageBitmap(await response.blob());
        const part = fit ? logoRegion(fit, bitmap.width, bitmap.height) : { x: 0, y: 0, w: bitmap.width, h: bitmap.height };
        const scale = Math.min(1, 800 / Math.max(part.w, part.h));
        const canvas = Object.assign(document.createElement('canvas'), { width: Math.max(1, Math.round(part.w * scale)), height: Math.max(1, Math.round(part.h * scale)) });
        const g = canvas.getContext('2d')!;
        g.fillStyle = '#fff'; g.fillRect(0, 0, canvas.width, canvas.height);
        g.drawImage(bitmap, -part.x * scale, -part.y * scale, bitmap.width * scale, bitmap.height * scale);
        bitmap.close();
        const blob = await new Promise<Blob | null>(done => canvas.toBlob(done, 'image/jpeg', 0.9));
        return blob ? { data: new Uint8Array(await blob.arrayBuffer()), width: canvas.width, height: canvas.height, alias: `image-${key}` } : null;
      } catch { return null; }
    })();
    images.set(key, loading);
    // A failure is not kept: the next document tries again.
    void loading.then(image => { if (!image) images.delete(key); });
  }
  return loading;
}

/** What a document's body draws with: `table` keeps every table inside this copy's area and repeats the
 * header and footer on each page it runs onto; `f` scales a font size and `w` a column width given for A4. */
interface Pen { doc: jsPDF; table: (options: UserOptions) => number; top: number; left: number; width: number; f: (pt: number) => number; gap: (mm: number) => number; w: (mm: number) => number; sign: (y: number) => number }

/** Draws one copy of a document per entry of `copies` (Original, Duplicate…) at the company's page size, portrait or
 * landscape as the print settings say, however many lines it has: the settings alone choose the sheet. Two copies a sheet
 * turn the sheet landscape and put them side by side (two A5 on an A4), with a cut line; a copy longer than its half runs on
 * to the next sheet in the same place. A copy that runs just past its page (onto a second) is drawn again with tighter rows,
 * which keeps it on one page when they fill it; when even those do not, it prints as first drawn. */
async function render(company: Company, title: string, reference: string, status: string, demo: boolean, fonts: PDFFonts | undefined, copies: string[], body: (pen: Pen) => void) {
  const settings = printOf(company);
  const show = new Set(settings.show);
  const logoFit = fitOf(company.logoFit);
  // The small settings (Settings → Printing → Fine settings): each one left out follows the usual look.
  const fine = settings.fine ?? {};
  const [pw, ph] = sheetOf(settings);
  // The fonts and images load together (each only once a page load); the document is then drawn in one go, without waiting.
  const [face, sign, logo] = await Promise.all([fonts || loadFonts(), imageData(settings.show.includes('signature') ? settings.signImage : ''), imageData(fine.letterheadMm ? '' : logoOf(company), logoFit)]);
  if (settings.perPage === 2) { const two = draw(2, ph, pw, false, false)!; return (two.pages === 2 && draw(2, ph, pw, true, true)?.doc) || two.doc; }
  const [W1, H1] = landscapeOf(settings) ? [ph, pw] : [pw, ph];
  const loose = draw(1, W1, H1, false, false)!;
  return (loose.pages === 2 && draw(1, W1, H1, true, true)?.doc) || loose.doc;

  /** The document on a W × H sheet, per copies to a sheet, with tight rows or not, and the most pages one copy takes; with
   * fit, null as soon as a copy runs onto a second page. */
  function draw(per: 1 | 2, W: number, H: number, tight: boolean, fit: boolean): { doc: jsPDF; pages: number } | null {
    const doc = withFonts(new jsPDF({ unit: 'mm', format: [W, H], orientation: W > H ? 'landscape' : 'portrait', compress: true, putOnlyUsedFonts: true }), face);
    doc.setProperties({ title: safeText(`${title} ${reference}`), subject: safeText(company.name), author: safeText(company.name), creator: 'AnnexOne' });
    // Each copy's frame; type and spacing shrink with it, and rows tighten on frames narrower than A4.
    const fw = W / per;
    const s = Math.min(1, Math.max(0.78, fw / 210));
    const c = tight || fw < 200 ? 0.6 : 1;
    // Margins and text size from the print settings; the accent colours the title, the rule under the header and the table heads.
    const m = fw * (({ narrow: 0.05, wide: 0.1 } as Record<string, number>)[settings.margin ?? ''] ?? 0.075);
    const ml = fine.leftMm ?? m, mr = fine.rightMm ?? m;
    const width = Math.max(30, fw - ml - mr);
    const size = textScale(settings.textSize) * (fine.textPct ?? 100) / 100;
    const f = (pt: number) => pt * s * size;
    const own = /^#[0-9a-f]{6}$/i.test(fine.colour ?? '') ? [1, 3, 5].map(i => parseInt(fine.colour!.slice(i, i + 2), 16)) as [number, number, number] : null;
    const accent = own ?? printAccents[settings.accent ?? '']?.rgb ?? printAccents[''].rgb, coloured = !!(own || settings.accent);
    const tint: Color = coloured ? accent.map(v => Math.round(v + (255 - v) * 0.9)) as [number, number, number] : 242;
    const gap = (mm: number) => mm * s * c * (fine.rowPct ?? 100) / 100;
    const w = (mm: number) => mm * width / 176;
    const lineMm = (pt: number, factor: number) => pt * 0.3528 * factor;
    const details = [show.has('businessType') ? company.businessType : '',
      show.has('companyAddress') ? [company.address, [company.city, company.state].filter(Boolean).join(', ') + (company.pincode ? ` - ${company.pincode}` : '')].filter(x => x?.trim()).join(', ') : '',
      [show.has('companyPhone') && company.phone ? `Phone ${company.phone}` : '', show.has('companyEmail') ? company.email : ''].filter(Boolean).join('  ·  '),
      [show.has('companyGstin') && company.gstin ? `GSTIN ${company.gstin}` : '', show.has('companyPan') && company.pan ? `PAN ${company.pan}` : ''].filter(Boolean).join('  ·  '),
      // A composition dealer's bills must say so (CGST Rules, rule 46A and 49): it collects no tax on what it sells.
      gstOf(company).scheme === 'composition' ? 'Composition taxable person, not eligible to collect tax on supplies' : ''].filter(Boolean).map(safeText);

    let fx = 0, copy = '', pages = new Set<number>();
    const left = () => fx + ml, right = () => fx + fw - mr;
    // The logo sits at the top left, as high as Settings → Business sets it (20 mm on A4 unless changed) and at most 1.7 times
    // as wide, and the business name and details beside it.
    const logoSize = logo ? logoBox(logoFit, logo.width / logo.height, s) : [0, 0];
    const textLeft = () => left() + (logoSize[0] ? logoSize[0] + 4 * s : 0);
    const textWidth = width * 0.6 - (logoSize[0] ? logoSize[0] + 4 * s : 0);
    // The header's height depends on the business details shown, not on the page, so it is measured once.
    doc.setFont('Inter', 'bold'); doc.setFontSize(f(15));
    // Paper with the business's heading already printed on it: that room stays clear, and its name and details are not printed again.
    const nameLines: string[] = fine.letterheadMm ? [] : doc.splitTextToSize(safeText(company.name), textWidth);
    doc.setFont('Inter', 'normal'); doc.setFontSize(f(7.8));
    const detailLines: string[] = (fine.letterheadMm ? [] : details ?? []).flatMap(d => doc.splitTextToSize(d, textWidth));
    const textHeight = lineMm(f(15), 1.15) * nameLines.length + 1.5 + lineMm(f(7.8), 1.35) * detailLines.length;
    const headerHeight = Math.max(textHeight, (fine.letterheadMm ? 17 : 20) * s, logoSize[1]);
    // A logo shorter than the name and details is centred beside them, neither up nor down.
    const logoTop = Math.max(0, (Math.max(textHeight, logoSize[1]) - logoSize[1]) / 2);
    const pad = fine.letterheadMm || (fine.topMm ?? m * 0.75);
    const contentTop = pad + headerHeight + 7 * s;
    // The footer's text stands 5 mm under its line, inside the bottom margin.
    const footerLine = fine.bottomMm === undefined ? H - m * 0.9 : H - fine.bottomMm - 6 * s;

    const header = () => {
      pages.add(doc.getCurrentPageInfo().pageNumber);
      const y = pad + lineMm(f(15), 0.8);
      if (logo) doc.addImage(logo.data, 'JPEG', left(), pad + logoTop, logoSize[0], logoSize[1], logo.alias);
      doc.setTextColor(23); doc.setFont('Inter', 'bold'); doc.setFontSize(f(15));
      if (nameLines.length) doc.text(nameLines, textLeft(), y, { lineHeightFactor: 1.15 });
      doc.setFont('Inter', 'normal'); doc.setFontSize(f(7.8)); doc.setTextColor(80);
      if (detailLines.length) doc.text(detailLines, textLeft(), y + lineMm(f(15), 1.15) * (nameLines.length - 1) + 1.5 + lineMm(f(7.8), 1.25), { lineHeightFactor: 1.35 });
      doc.setTextColor(...accent); doc.setFont('Inter', 'bold'); doc.setFontSize(f(10.5));
      doc.text(safeText(title), right(), y, { align: 'right' });
      doc.setFont('Inter', 'normal'); doc.setFontSize(f(8)); doc.setTextColor(90);
      doc.text(doc.splitTextToSize(safeText(reference), width * 0.35), right(), y + 5.5 * s, { align: 'right', lineHeightFactor: 1.25 });
      if (copy) { doc.setFont('Inter', 'bold'); doc.setTextColor(23); doc.text(safeText(copy.toUpperCase()), right(), y + 11 * s, { align: 'right' }); doc.setFont('Inter', 'normal'); doc.setTextColor(90); }
      doc.setFontSize(f(7.5));
      doc.text(safeText(status.replaceAll('_', ' ').toUpperCase()), right(), y + (copy ? 15.5 : 11) * s, { align: 'right' });
      doc.setDrawColor(...accent); doc.setLineWidth(coloured ? .6 : .4); doc.line(left(), pad + headerHeight + 2.5 * s, right(), pad + headerHeight + 2.5 * s);
    };
    // The lines of every table: a thin one under each row unless chosen otherwise.
    const rules = fine.lines === 'none' ? { lineWidth: 0 } : fine.lines === 'grid' ? { lineColor: 190, lineWidth: .15 } : fine.lines === 'bold' ? { lineColor: 120, lineWidth: { bottom: .35 } } : { lineColor: 225, lineWidth: { bottom: .15 } };
    const table = (options: UserOptions) => {
      autoTable(doc, {
        theme: 'plain', rowPageBreak: 'avoid', showHead: 'everyPage', willDrawPage: header, ...options,
        margin: { left: left(), right: W - right(), top: contentTop, bottom: H - footerLine + 4, ...(options.margin as object) },
        styles: { font: 'Inter', fontStyle: 'normal', fontSize: f(9), textColor: 45, cellPadding: { top: gap(3.2), right: 2.5 * s, bottom: gap(3.2), left: 2.5 * s }, overflow: 'linebreak', ...rules, valign: 'top', ...options.styles },
        headStyles: { fillColor: tint, textColor: coloured ? accent : 25, font: 'Inter', fontStyle: 'bold', fontSize: f(8.3), lineWidth: { top: .2, bottom: .2 }, lineColor: 210, ...options.headStyles },
      });
      return (doc as jsPDF & { lastAutoTable: { finalY: number } }).lastAutoTable.finalY;
    };
    // "For <business>", the signature (or a blank line to sign on) and its label, kept together at the right.
    const signature = (y: number) => !show.has('signature') ? y : table({ startY: y + gap(8), pageBreak: 'avoid', tableWidth: w(70), margin: { left: right() - w(70) },
      body: [[`For ${safeText(company.name)}`], [''], [safeText(settings.signLabel || 'Authorised Signatory')]],
      styles: { halign: 'center', fontSize: f(8.5), cellPadding: 1.5 * s, lineWidth: 0 },
      didParseCell: ({ row, cell }) => { if (row.index === 1) cell.styles.minCellHeight = fine.signMm ?? 15 * s; if (row.index === 2) { cell.styles.lineWidth = { top: .3 }; cell.styles.lineColor = 60; } if (row.index === 0) cell.styles.fontStyle = 'bold'; },
      didDrawCell: ({ row, cell }) => {
        if (row.index !== 1 || !sign) return;
        const h = cell.height - 2, wd = Math.min(cell.width - 4, h * sign.width / sign.height);
        doc.addImage(sign.data, 'JPEG', cell.x + (cell.width - wd) / 2, cell.y + 1, wd, wd * sign.height / sign.width, sign.alias);
      } });

    let slot = 0, startPage = 1, most = 1;
    for (const [i, name] of copies.entries()) {
      // Two a sheet: the next copy takes the right half unless the last one ran onto another page.
      if (i > 0) {
        if (slot < per - 1 && doc.getNumberOfPages() === startPage) slot++;
        else { doc.addPage([W, H], W > H ? 'landscape' : 'portrait'); slot = 0; }
      }
      startPage = doc.getNumberOfPages();
      doc.setPage(startPage);
      fx = slot * fw; copy = name; pages = new Set();
      if (slot > 0) { doc.setDrawColor(150); doc.setLineWidth(.2); doc.setLineDashPattern([2, 2], 0); doc.line(fx, 4, fx, H - 4); doc.setLineDashPattern([], 0); }
      body({ doc, table, top: contentTop, left: left(), width, f, gap, w, sign: signature });
      // Too long for its page: the caller draws it another way.
      if (fit && pages.size > 1) return null;
      most = Math.max(most, pages.size);
      // Each copy's footer numbers its own pages.
      const sheetsUsed = [...pages].sort((a, b) => a - b);
      for (const [k, page] of sheetsUsed.entries()) {
        doc.setPage(page); doc.setFont('Inter', 'normal'); doc.setFontSize(f(7.5)); doc.setTextColor(110);
        doc.setDrawColor(225); doc.setLineWidth(.15); doc.line(left(), footerLine, right(), footerLine);
        doc.text(demo ? 'SAMPLE DATA - DEMONSTRATION ONLY' : [settings.footer ? safeText(settings.footer) : '', fine.stamp === 'hide' ? '' : `Generated ${date(businessToday())} - Amounts in INR`].filter(Boolean).join('  ·  '), left(), footerLine + 5 * s, { maxWidth: width * 0.75 });
        doc.text([copy, sheetsUsed.length > 1 && fine.pageNo !== 'hide' ? `${k + 1} / ${sheetsUsed.length}` : ''].filter(Boolean).join('  ·  '), right(), footerLine + 5 * s, { align: 'right' });
      }
      doc.setPage(doc.getNumberOfPages());
    }
    return { doc, pages: most };
  }
}

// The party's details, each shown or left out by the print settings.
function partyLines(customer: ERPRecord | undefined, fallback: string, show: Set<string>) {
  return [customer?.name || fallback || '-', show.has('partyBusiness') ? customer?.businessName : '', show.has('partyAddress') ? [customer?.address, customer?.city, customer?.state].filter(Boolean).join(', ') : '', show.has('partyEmail') ? customer?.email : '',
    show.has('partyPhone') ? customer?.phones?.join(', ') : '', show.has('partyGstin') && customer?.gstin ? `GSTIN: ${customer.gstin}` : ''].filter(Boolean).map(safeText).join('\n');
}

/** Builds a downloadable document without invoking browser print. Optional fonts support repeatable server-side QA. */
async function drawRecordPDFPages(record: ERPRecord, company: Company, records: ERPRecord[], metal: Metal = 'Gold', demo = false, fonts?: PDFFonts) {
  if (record.kind === 'customers') return buildCustomerStatementPDF(record, company, records, {}, metal, demo, fonts);
  if (record.kind === 'employees') return buildEmployeeStatementPDF(record, company, records, {}, demo, fonts);
  // Each kind prints with its page's settings (Settings → Printing: invoices with or without tax, estimates…), else the general ones.
  company = forPage(company, pageOfRecord(record));
  const settings = printOf(company);
  const show = new Set(settings.show);
  // A composition dealer issues a bill of supply, not a tax invoice, for what it sells.
  const supply = gstOf(company).scheme === 'composition';
  const invoiceTitles: Record<string, string> = { sales: supply ? 'BILL OF SUPPLY' : record.noTax ? 'SALES INVOICE' : 'TAX INVOICE', retail: supply ? 'BILL OF SUPPLY' : record.noTax ? 'RETAIL INVOICE' : 'RETAIL TAX INVOICE', purchase: 'PURCHASE INVOICE', sales_return: 'SALES RETURN', purchase_return: 'PURCHASE RETURN' };
  const titles: Record<string, string> = { invoices: invoiceTitles[record.type || 'sales'], retail: invoiceTitles.retail, estimates: 'ESTIMATE', payments: record.direction === 'paid' ? 'PAYMENT VOUCHER' : 'PAYMENT RECEIPT', orders: 'ORDER', expenses: record.direction === 'income' ? 'INCOME RECEIPT' : 'EXPENSE VOUCHER', products: 'PRODUCT SHEET', commodities: record.direction === 'check' ? 'METAL STOCK CHECK' : 'METAL STOCK ENTRY', works: 'WORK ENTRY', wages: 'WORK PAYMENT VOUCHER' };
  const customer = records.find(row => ['customers', 'employees'].includes(row.kind) && row.id === record.customerId);
  const linkedInvoice = records.find(row => row.kind === 'invoices' && row.id === record.invoiceId);
  const vendor = (record.kind === 'invoices' && (record.type || '').startsWith('purchase')) || (record.kind === 'payments' && record.direction === 'paid');
  const customerLabel = record.kind === 'retail' ? 'BUYER' : record.kind === 'payments' ? (vendor ? 'PAID TO' : 'RECEIVED FROM') : record.kind === 'works' ? 'EMPLOYEE' : record.kind === 'wages' ? 'PAID TO' : record.kind === 'estimates' ? 'PREPARED FOR' : vendor ? 'SUPPLIER' : 'CUSTOMER';
  // Original, Duplicate and Triplicate are copies of documents given to a party.
  const copies = ['invoices', 'retail', 'estimates', 'orders', 'payments'].includes(record.kind) ? settings.copies : [''];
  // Bills, estimates and orders to a customer carry the bank account, a UPI QR code for what is due (the total on an estimate or
  // order) and the terms, as the print settings give them; a purchase or a return is not paid this way.
  const billed = ['invoices', 'retail', 'estimates', 'orders'].includes(record.kind) && !vendor && !['sales_return', 'purchase_return'].includes(record.type);
  const payDue = record.kind === 'invoices' || record.kind === 'retail' ? Math.max(0, record.amountPaise - record.paidPaise) : record.amountPaise;
  // The bank account and UPI ID are business details (Settings → Business).
  const bank = billed ? company.bank : undefined;
  const bankLines = bank ? [bank.name && `Bank: ${bank.name}`, bank.holder && `Account name: ${bank.holder}`, bank.account && `Account no.: ${bank.account}`, bank.ifsc && `IFSC: ${bank.ifsc}`, bank.branch && `Branch: ${bank.branch}`].filter(Boolean) as string[] : [];
  const upi = billed && company.upi && show.has('upiQr') && payDue > 0 ? company.upi : '';
  const upiQr = upi ? upiLink(upi, company.name, payDue, record.code) : '';
  const document = await render(company, titles[record.kind], record.code, record.status, demo, fonts, copies, ({ doc, table, top, left, f, gap, w, sign }) => {
    let y = table({ startY: top, head: [[customerLabel, 'DOCUMENT DETAILS']],
      body: [[record.kind === 'retail' ? safeText([record.name, show.has('partyBusiness') ? record.businessName : '', show.has('partyPhone') ? record.phones.join(', ') : '', show.has('partyAddress') ? record.city : ''].filter(Boolean).join('\n')) : record.customerId ? partyLines(customer, record.customerName, show) : safeText(record.name || record.code),
        [`Reference: ${record.code}`, `Date: ${date(record.date)}`, record.dueDate ? `${record.kind === 'estimates' ? 'Valid until' : 'Due date'}: ${date(record.dueDate)}` : '', linkedInvoice ? `Invoice: ${linkedInvoice.code}` : '',
          record.kind === 'invoices' || record.kind === 'retail' ? `Bill: ${record.noTax ? 'Without tax' : 'With tax'}` : '', record.metal ? `Metal: ${record.metal}` : ''].filter(Boolean).join('\n')]],
      columnStyles: { 0: { cellWidth: w(100) }, 1: { cellWidth: w(76) } },
    });

    // An imitation metal (Brass) has no touch or fine: its lines show pieces, and its balances only the amount.
    const imitation = isImitation(settingsOf(company), record.metal);
    // Weight lines, fine and the labour rate by weight are in the metal's unit (Settings → Metals): g and ₹ a gram, or kg and ₹ a kg.
    const unit = unitOf(settingsOf(company), record.metal);
    const wu = (mg: number) => weightIn(mg, unit);
    // What rates read per: those of the metal's weight lines and fine cuts, and those kept by the gram (With Tax, retail, products).
    const per = rateUnits[unit], perGram = rateUnits.g;
    // The party's balance in the document's metal, one under the other: before this document, what it added or removed, and
    // after it with the date and time it was posted. All three are what the server saved on the document as it posted it. Up
    // to v2.01 a "Live fine" row read the party from the lists in memory, which still hold the party as it was before a bill
    // just saved, so a PDF made right after a save printed the before fine as the live one.
    const balanceTable = (r: ERPRecord, startY: number) => {
      if (!show.has('balance')) return startY;
      const right = (content: string) => ({ content, styles: { halign: 'right' as const } });
      const fineHead = `FINE ${r.metal.toUpperCase()} (${unit})`;
      if (!r.balance) {
        // A draft has posted nothing, so the party's closing fine as it stands now is all there is to say.
        if ((r.kind === 'invoices' || r.kind === 'payments') && customer && !imitation) {
          return table({ startY: startY + gap(5), head: [['PARTY BALANCE', right(fineHead)]], pageBreak: 'avoid',
            body: [[`Closing fine · ${dateTime(new Date().toISOString())}`, owedText(fineOf(customer, r.metal), wu)]],
            columnStyles: { 0: { cellWidth: w(126) }, 1: { cellWidth: w(50), halign: 'right' } } });
        }
        return startY;
      }
      const b = r.balance, savedAt = dateTime(b.at);
      // Added makes the balance larger on the side it was on (Dr or Cr), so the words read right for a supplier's Cr too.
      const moved = (before: number, after: number, format: (n: number) => string) => {
        const by = (after - before) * (Math.sign(before) || Math.sign(after));
        return by > 0 ? `Added ${format(by)}` : by < 0 ? `Removed ${format(-by)}` : 'No change';
      };
      // Fine stands first, as it is what gold and silver are counted in; an imitation metal has the amount alone.
      const rows = (fine: string, money: string) => imitation ? [money] : [fine, money];
      return table({ startY: startY + gap(5), head: [['PARTY BALANCE', ...rows(fineHead, 'AMOUNT (INR)').map(right)]], pageBreak: 'avoid',
        body: [
          ['Before', ...rows(owedText(b.beforeFineMg, wu), owedText(b.beforePaise, amount))],
          [r.kind === 'payments' ? 'This payment' : 'This invoice', ...rows(moved(b.beforeFineMg, b.afterFineMg, wu), moved(b.beforePaise, b.afterPaise, amount))],
          [savedAt ? `After · ${savedAt}` : 'After', ...rows(owedText(b.afterFineMg, wu), owedText(b.afterPaise, amount))],
        ],
        didParseCell: ({ section, row, cell }) => { if (section === 'body' && row.index === 2) { cell.styles.fontStyle = 'bold'; cell.styles.fillColor = 247; } },
        columnStyles: { 0: { cellWidth: w(80) }, 1: { cellWidth: w(imitation ? 96 : 48), halign: 'right' }, 2: { cellWidth: w(48), halign: 'right' } } });
    };
    if (record.kind === 'invoices' || record.kind === 'retail' || record.kind === 'estimates' || (record.kind === 'orders' && record.lines?.length)) {
      // Bag details and HSN codes print only when chosen; the description takes their room.
      type Column = [string, number, (l: ERPRecord['lines'][number]) => string];
      const style = lineStyle(record);
      // A metal counted in pieces (General): lines with no weight leave the weight columns out.
      const noWeight = imitation && (record.lines || []).length > 0 && (record.lines || []).every(l => !l.weightMg);
      const columns: Column[] = style === 'retail' ? [
        ['Product', 40, l => safeText(l.description)], ['Qty (g)', 26, l => weight(l.netWeightMg)], [`Rate / ${perGram}`, 30, l => l.retailUnit === 'fixed' ? '-' : retailGram(l)],
        ['Labour', 30, l => l.retailUnit ? `${l.pieces} x ${rateAmount(l.ratePaise, l.rateMilli)}\n= ${amount(retailLabour(l))}` : amount(retailLabour(l))], ['Amount (INR)', 30, l => amount(l.amountPaise)],
      ] : style === 'tax' ? [
        ['Name', 40, l => safeText(l.description)], ...(show.has('hsn') ? [['HSN', 22, l => safeText(l.hsn || '-')] as Column] : []), noWeight ? ['Pieces', 26, l => String(l.pieces || 0)] as Column : ['Qty (g)', 26, l => weight(l.netWeightMg)],
        [noWeight ? 'Rate / piece' : `Rate / ${perGram}`, 26, l => noWeight ? rateAmount(l.ratePaise, l.rateMilli) : perGram === 'kg' && !l.netWeightMg && l.pieces ? `${rateAmount(l.ratePaise, l.rateMilli)} / pc` : gramRate(l.ratePaise, l.rateMilli)], ['GST', 16, l => pct(l.taxBps)], ['Amount (INR)', 30, l => amount(l.amountPaise)],
      ] : [
        ['Description', 36, l => safeText(`${l.label || l.description}${l.label ? ` (${l.description})` : ''}\n${l.metal}${show.has('hsn') && l.hsn ? ` / HSN ${l.hsn}` : ''}${l.note ? `\n${l.note}` : ''}${sampleRow(l)}`)],
        ...(noWeight ? [] : [[`Weight (${unit})`, 18, l => imitation && !l.weightMg ? '-' : wu(l.weightMg)] as Column]),
        // A metal without touch (General) has no bags, so its lines print no bags and no net beside the weight.
        // v1.79: each bag row as its number of bags and the weight of one bag, not only the bags' total weight.
        ...(show.has('bags') && !imitation ? [[`Bags (no. x ${unit})`, 20, l => bagRows(l, unit)] as Column] : []),
        ...(imitation ? [] : [[`Net (${unit})`, 18, l => wu(l.netWeightMg || l.weightMg)] as Column]),
        ...(imitation ? [['Pieces', 18, l => l.pieces ? String(l.pieces) : '-'] as Column] : [['Purity + wstg', 24, l => `${l.touchBps ? pct(l.touchBps) : 'Awaited'}${l.touchToBps ? ` - ${pct(l.touchToBps)}` : ''} + ${pct(l.wastageBps)}`], [`Fine (${unit})`, 18, l => wu(l.fineMg)]] as Column[]),
        [noWeight ? 'Rate (INR)' : `Rate (INR / ${per})`, per === 'kg' ? 25 : 22, l => l.rateType === 'piece' ? `${l.pieces} pc x ${rateAmount(l.ratePaise, l.rateMilli)}` : unitRateText(l.ratePaise, per)], ['Amount (INR)', 20, l => amount(l.amountPaise)],
      ];
      columns[0][1] += 176 - columns.reduce((t, c) => t + c[1], 0);
      y = table({ startY: y + gap(9), head: [columns.map(c => c[0])], body: (record.lines || []).map(line => columns.map(c => c[2](line))),
        styles: { fontSize: f(8), cellPadding: { top: gap(3), right: 1.8, bottom: gap(3), left: 1.8 } },
        columnStyles: Object.fromEntries(columns.map((c, i) => [i, { cellWidth: w(c[1]), halign: i ? 'right' : 'left' }])),
        didParseCell: ({ section, column, cell }) => { if (section === 'head' && column.index) cell.styles.halign = 'right'; },
      });
      const subtotal = (record.lines || []).reduce((sum, line) => sum + line.amountPaise, 0);
      const totalWeightMg = (record.lines || []).reduce((sum, line) => sum + (line.weightMg || 0), 0);
      const totalNetMg = (record.lines || []).reduce((sum, line) => sum + (line.netWeightMg || line.weightMg || 0), 0);
      const weightRows: [string, string][] = noWeight ? [] : style === 'full' && !imitation
        ? [...(totalWeightMg > 0 ? [[`Total weight (${unit})`, wu(totalWeightMg)] as [string, string]] : []), ...(totalNetMg > 0 && totalNetMg !== totalWeightMg ? [[`Total net (${unit})`, wu(totalNetMg)] as [string, string]] : [])]
        : (totalNetMg > 0 ? [[`Total weight (${style === 'full' ? unit : 'g'})`, style === 'full' ? wu(totalNetMg) : weight(totalNetMg)]] : []);
      const fine = Object.entries(fineByMetal(record.lines || [])).filter(([, mg]) => mg);
      const fineUnit = (m: string) => style === 'full' ? unitOf(settingsOf(company), m) : 'g';
      const totals = [...weightRows, ...fine.map(([m, mg]) => [`Fine ${m.toLowerCase()} (${fineUnit(m)})`, weightIn(mg, fineUnit(m))]),
        ['Subtotal', amount(subtotal)], ...(record.discountPaise ? [['Discount', `- ${amount(record.discountPaise)}`]] : []), ...(record.noTax ? [['Tax', 'Without tax']] : gstRows(record.lines || [], record.igst).map(x => [x.label, amount(x.paise)])), ['Total (INR)', amount(record.amountPaise)]];
      if (record.kind === 'invoices' || record.kind === 'retail') {
        const paid = record.kind === 'retail' ? retailPaid(record) : billPaid(record, records);
        totals.push(...(paid.methods.length ? paid.methods.map(([method, paise]) => [`Paid by ${safeText(method)}`, amount(paise)]) : [['Paid', amount(record.paidPaise)]]), ...(paid.returned ? [['Change returned', amount(paid.returned)]] : []), ['Balance due', amount(record.amountPaise - record.paidPaise)]);
      }
      y = table({ startY: y + gap(6), body: totals, tableWidth: w(86), margin: { left: left + w(90) }, pageBreak: 'avoid',
        columnStyles: { 0: { cellWidth: w(44) }, 1: { cellWidth: w(42), halign: 'right' } },
        didParseCell: ({ row, cell }) => { if (['Total (INR)', 'Balance due'].includes(String(row.raw && (row.raw as string[])[0]))) { cell.styles.fontStyle = 'bold'; cell.styles.textColor = 20; cell.styles.fillColor = 245; } },
      });
      if (show.has('amountWords') && record.amountPaise) y = table({ startY: y + gap(3), body: [[`Amount in words: ${amountInWords(record.amountPaise)}`]], pageBreak: 'avoid', styles: { fontSize: f(8.3), fontStyle: 'bold', textColor: 40, lineWidth: 0, cellPadding: { top: gap(2), right: 2.5, bottom: gap(2), left: 2.5 } } });
      if (style !== 'retail') y = balanceTable(record, y);
      // Pay to: the bank account and the UPI ID, with the QR code that pays what is due beside them.
      if (bankLines.length || upi) {
        const lines = [...bankLines, ...(company.upi && billed ? [`UPI: ${company.upi}`] : []),...(upi ? [`Scan to pay ${amount(payDue)} INR with any UPI app`] : [])].map(safeText);
        // Its size is set under Fine settings; else it takes its column.
        const qr = settings.fine?.qrMm ? Math.min(settings.fine.qrMm, w(100)) + 2 : 0;
        y = table({ startY: y + gap(6), head: [[upi ? { content: 'PAY TO', colSpan: 2 } : 'PAY TO']], body: [upi ? [lines.join('\n'), ''] : [lines.join('\n')]], pageBreak: 'avoid',
          columnStyles: upi ? { 0: { cellWidth: w(176) - (qr || w(36)) }, 1: { cellWidth: qr || w(36), minCellHeight: qr || w(34) } } : { 0: { cellWidth: w(176) } },
          styles: { fontSize: f(8.3), lineWidth: 0 },
          didDrawCell: ({ section, column, cell }) => { if (section === 'body' && column.index === 1 && upiQr) { const side = Math.min(cell.width, cell.height) - 2; drawQR(doc, upiQr, cell.x + cell.width - side - 1, cell.y + 1, side, settings.codes); } } });
      }
      if (billed && settings.terms) y = table({ startY: y + gap(6), head: [['TERMS AND CONDITIONS']], body: [[safeText(settings.terms)]], pageBreak: 'avoid', styles: { fontSize: f(7.8), textColor: 70, lineWidth: 0 } });
      if (record.kind === 'estimates' || record.status === 'draft') y = table({ startY: y + gap(5), body: [[record.kind === 'estimates' ? 'This estimate is a quotation and does not record a sale or payment.' : 'DRAFT - This invoice has not been issued and has not deducted stock.']], styles: { textColor: 85, cellPadding: gap(3), fillColor: 247, lineWidth: 0 }, pageBreak: 'avoid' });
    } else if (record.kind === 'payments') {
      // A payment's rows (cash, fine, fine cut), then the total of each kind that has several rows, which stands out.
      const several = (mode: string) => partsOf(record).filter(p => p.mode === mode).length > 1;
      const verb = record.direction === 'paid' ? 'paid' : 'received';
      const rows = partsOf(record).map(p => p.mode === 'cash' ? [`Cash ${verb} · ${safeText(p.method)} (INR)`, amount(p.amountPaise)] : p.mode === 'fine' ? [`Fine ${record.metal.toLowerCase()} ${verb}${p.weightMg && p.touchBps ? `: ${wu(p.weightMg)} ${unit} x ${(p.touchBps / 100).toFixed(2)}% purity` : ''} (${unit})`, wu(p.fineMg)] : [`Fine cut: ${p.weightMg && p.touchBps ? `${wu(p.weightMg)} ${unit} x ${(p.touchBps / 100).toFixed(2)}% = ` : ''}${wu(p.fineMg)} ${unit} x ${unitRateText(cutKgPaise(p), per)} / ${per} (INR)`, amount(p.amountPaise)]);
      const totals = [
        ...(several('cash') ? [[`Total cash ${verb} (INR)`, amount(record.amountPaise)]] : []),
        ...(several('fine') ? [[`Total fine ${record.metal.toLowerCase()} ${verb} (${unit})`, wu(record.fineMg)]] : []),
        ...(several('cut') ? [[`Total fine cut: ${wu(record.cutFineMg)} ${unit} fine (INR)`, amount(record.cutPaise)]] : []),
      ];
      const strong = new Set((totals.length ? totals : rows).map(row => row[0]));
      y = table({ startY: y + gap(9), head: [['PAYMENT DETAILS', '']], body: [...rows, ...totals,
        ...(record.cash?.length ? [['Cash counter', record.cash.map(n => `${n.count} x ${amount(n.valuePaise)}`).join(' + ')]] : []), ...(record.returnPaise ? [['Change returned (INR)', amount(record.returnPaise)]] : []),
        ['Against invoice', safeText(linkedInvoice?.code || record.invoiceId || '-')], ['Payment reference', safeText(record.code)],
      ], columnStyles: { 0: { cellWidth: w(105) }, 1: { cellWidth: w(71), halign: 'right' } },
      didParseCell: ({ section, row, cell }) => { if (section === 'body' && strong.has(String((row.raw as string[])[0]))) { cell.styles.fontStyle = 'bold'; cell.styles.fontSize = f(12); cell.styles.fillColor = 247; } },
      });
      if (show.has('amountWords') && record.amountPaise) y = table({ startY: y + gap(3), body: [[`Amount in words: ${amountInWords(record.amountPaise)}`]], pageBreak: 'avoid', styles: { fontSize: f(8.3), fontStyle: 'bold', textColor: 40, lineWidth: 0, cellPadding: { top: gap(2), right: 2.5, bottom: gap(2), left: 2.5 } } });
      y = balanceTable(record, y);
    } else {
      const details = record.kind === 'products' ? [
        ['Product', safeText(record.name)], ['Category / metal', safeText(`${record.category || '-'} / ${record.metal}`)], ['HSN / QR code', safeText(`${record.hsn || '-'} / ${record.qrCode || '-'}`)], ['Tax slab', pct(record.taxBps)],
        [`Sale rate / ${perGram} (INR)`, gramRate(record.saleRatePaise)], [`Purchase rate / ${perGram} (INR)`, gramRate(record.purchaseRatePaise)], ['Sale / purchase wastage', `${pct(record.saleWastageBps)} / ${pct(record.purchaseWastageBps)}`], ['Minimum stock (g)', weight(record.minStockMg)],
        ...(record.stocks || []).flatMap(stock => imitation ? [['Stock (g)', weight(stock.weightMg)], ['Stock (pieces)', String(stock.pieces ?? 0)]] : [[`Stock at ${pct(stock.touchBps)} purity (g)`, weight(stock.weightMg)]]), ['Total stock (g)', weight((record.stocks || []).reduce((sum, stock) => sum + stock.weightMg, 0))],
      ] : record.direction === 'check' ? [
        ['Metal', safeText(record.metal)], ['Physical stock (g)', weight(record.weightMg)], ['Computer stock (g)', weight(record.bookMg)], ['Difference (g)', signedWeight(record.weightMg - record.bookMg)], ['Date', date(record.date)],
      ] : record.kind === 'commodities' ? [
        ['Entry', safeText(record.name)], ['Metal / purity', safeText(`${record.metal} / ${record.purity || '-'}`)], [record.direction === 'out' ? 'Removed (g)' : 'Added (g)', weight(record.weightMg)],
        ['Source', safeText(record.paymentId ? `Fine payment from ${record.customerName}` : 'Entered by hand')], ['Date', date(record.date)],
      ] : record.kind === 'works' ? [
        ['Template', safeText(workLabel(record, company))], ['Work type', safeText(workTypeOf(record)?.label || record.type)], ...(workTypeOf(record)?.fields ?? []).map(x => [workHead(x), safeText(workCell(record, x, workShow) || '-')]),
      ] : record.kind === 'wages' ? [
        ['Paid (INR)', amount(record.amountPaise)], ...(wageWeight(record) ? [[record.fineMg ? 'Fine weight (g)' : 'Weight (g)', weight(wageWeight(record))]] : []), ...(record.cutPaise ? [[`Weight rate (INR a ${perGram === 'kg' ? 'kg' : 'gram'})`, gramRate(record.ratePaise)], ['Weight value, in the amount (INR)', amount(record.cutPaise)]] : []), ['Payment method', safeText(record.method || '-')], ['Date', date(record.date)], ...(record.balance ? [['Balance after', owedText(record.balance.afterPaise, amount)], ...(!imitation && (record.fineMg || record.balance.beforeFineMg || record.balance.afterFineMg) ? [['Weight after (g)', owedText(record.balance.afterFineMg, weight)]] : [])] : []),
      ] : [...(record.kind === 'expenses' ? [['Type', record.direction === 'income' ? 'Income (received)' : 'Expense (paid)']] : []), ['Description', safeText(record.name)], ['Amount (INR)', amount(record.amountPaise)], ['Category', safeText(record.category || '-')], ...(record.kind === 'expenses' ? [[record.direction === 'income' ? 'Received by' : 'Payment method', safeText(record.method || '-')]] : [])];
      y = table({ startY: y + gap(8), head: [['DETAIL', 'VALUE']], body: details, columnStyles: { 0: { cellWidth: w(85) }, 1: { cellWidth: w(91) } } });
    }
    if (record.notes && show.has('notes')) y = table({ startY: y + gap(9), head: [['NOTES']], body: [[safeText(record.notes)]], tableWidth: w(176) });
    if (record.comments?.length && show.has('comments')) y = table({ startY: y + gap(9), head: [['COMMENTS']], body: record.comments.map(c => [safeText(`${c.text}\n${c.by} - ${date(c.at.slice(0, 10))}`)]), tableWidth: w(176) });
    if (record.kind !== 'products') sign(y);
  });
  return { document, filename: fileName(record.code || record.id) };
}

/** A sample tax invoice drawn with print settings not saved yet, so Settings → Printing can show how they look. It opens in tab (opened
 * by the click, before the fonts load, so no pop-up blocker stops it), or downloads when there is none. */
export async function previewPrintPDF(company: Company, metal: Metal, tab: Window | null, page: PrintPage | 'general' = 'general') {
  // General shows the general settings alone; a page, its own (a sample of what it prints).
  if (page === 'general') company = { ...company, print: { ...printOf(company), pages: undefined } };
  const line = (description: string, weightMg: number, ratePaise: number) => { const amountPaise = Math.round(weightMg * ratePaise / 1000); return { productId: '', description, hsn: '7113', metal, touchBps: 9160, weightMg, bags: [], bagCount: 0, bagWeightMg: 0, netWeightMg: weightMg, wastageBps: 0, fineMg: 0, rateType: 'qty' as const, pieces: 0, ratePaise, taxBps: 300, amountPaise, taxPaise: Math.round(amountPaise * 0.03), rackId: '', rackName: '' }; };
  const lines = [line('Sample Necklace 22K', 18450, 685000), line('Sample Ring 22K', 4120, 685000)];
  const customer: ERPRecord = { ...blankRecord('customers'), id: 'preview-customer', code: 'CUS-PREVIEW', name: 'Sample Customer', businessName: 'Sample Jewellers', phones: ['98765 43210'], email: 'customer@example.com', address: '12 Market Road', city: company.city || 'Rajkot', state: company.state || 'Gujarat', gstin: '' };
  const record: ERPRecord = { ...blankRecord('invoices'), id: 'preview', code: 'INV-PREVIEW', customerId: customer.id, customerName: customer.name, status: 'issued', type: 'sales', date: today(), metal, lines, amountPaise: lines.reduce((t, l) => t + l.amountPaise + l.taxPaise, 0), paidPaise: 0, notes: 'This is a preview of the print settings.' };
  if (page === 'invoice') record.noTax = true;
  if (page === 'estimates' || page === 'orders') { record.kind = page; record.code = page === 'orders' ? 'ORD-PREVIEW' : 'EST-PREVIEW'; record.status = page === 'orders' ? 'open' : 'draft'; }
  if (page === 'retail') Object.assign(record, { kind: 'retail', type: 'retail', code: 'RTL-PREVIEW', customerId: '', name: 'Sample Buyer', businessName: 'Sample Jewellers', phones: ['98765 43210'], city: customer.city });
  // A payment receipt: cash and fine received against the sample customer.
  const payment: ERPRecord = { ...blankRecord('payments'), id: 'preview-pay', code: 'PAY-PREVIEW', customerId: customer.id, customerName: customer.name, status: 'completed', direction: 'received', date: today(), metal, amountPaise: 2500000, fineMg: 10000,
    parts: [{ mode: 'cash', method: 'Cash', amountPaise: 2500000, fineMg: 0, ratePaise: 0 }, { mode: 'fine', method: '', amountPaise: 0, fineMg: 10000, ratePaise: 0, weightMg: 10917, touchBps: 9160 }], notes: 'This is a preview of the print settings.' };
  const employee: ERPRecord = { ...blankRecord('employees'), id: 'preview-employee', code: 'EMP-PREVIEW', name: 'Sample Employee', phones: ['98765 43211'] };
  const { document: doc, filename } = page === 'statement' ? await buildCustomerStatementPDF(customer, company, [customer, record], {}, metal)
    : page === 'employee' ? await buildEmployeeStatementPDF(employee, company, [employee]) : page === 'payments' ? await buildRecordPDF(payment, company, [customer], metal)
    : page === 'delivery' ? await buildDeliverySlipPDF({ ...record, code: 'INV-PREVIEW' }, company, [customer]) : await buildRecordPDF(record, company, [customer], metal);
  if (!tab) { savePDF(doc, filename); return; }
  tab.location.href = URL.createObjectURL(doc.output('blob'));
}

export async function exportRecordPDF(record: ERPRecord, company: Company, records: ERPRecord[], metal: Metal = 'Gold', demo = false) {
  const result = await buildRecordPDF(record, forPDF(company), records, metal, demo);
  savePDF(result.document, result.filename);
}

/** Print: a record's PDF (a customer's or employee's statement) in this browser's print dialog. */
export async function printRecordPDF(record: ERPRecord, company: Company, records: ERPRecord[], metal: Metal = 'Gold') {
  await printDocument(() => buildRecordPDF(record, company, records, metal));
}

/** Instant Print: the same PDF (a rack: its label, at the rack label size) printed at once on AnnexOne Desktop; the answer says where.
 * options: a customer's or employee's statement as the Instant Print window chose it. */
export async function instantPrintRecord(record: ERPRecord, company: Company, records: ERPRecord[], metal: Metal = 'Gold', rackLabel?: LabelSize, options?: PrintOptions): Promise<string> {
  if (options && record.kind === 'customers') return instantCustomerStatement(record, company, records, {}, metal, options);
  if (options && record.kind === 'employees') return instantEmployeeStatement(record, company, records, {}, options);
  return instantPrint(company, record, record.kind === 'racks' ? () => buildRackSheetsPDF([record], records, undefined, rackLabel) : () => buildRecordPDF(record, company, records, metal), undefined, undefined,
    () => import('./layoutvars').then(m => m.recordVars(record, company, records, metal)));
}

/** Instant Print of a statement as the Instant Print window chose it (none: the statements' sheet in Settings → Printing, once):
 * the PDF is drawn on that sheet, twice side by side when two a page, and AnnexOne Desktop prints it that many times. */
function instantStatement(company: Company, party: ERPRecord, title: string, options: PrintOptions | undefined, build: (company: Company) => Promise<Printable>, vars?: () => Promise<Record<string, unknown>>) {
  // The statement's page (customer or employee) first, then the window's choice over it.
  const page = forPage(company, party.kind === 'employees' ? 'employee' : 'statement');
  const sheet = options ? withPrintOptions(page, options) : page;
  return instantPrint(sheet, party, () => build(sheet), title, options?.copies, vars);
}

/** A customer's statement for a period, in this browser's print dialog. */
export async function printCustomerStatement(customer: ERPRecord, company: Company, records: ERPRecord[], range: StatementRange = {}, metal: Metal = 'Gold') {
  await printDocument(() => buildCustomerStatementPDF(customer, company, records, range, metal));
}

/** A customer's statement for a period, printed at once on AnnexOne Desktop. */
export async function instantCustomerStatement(customer: ERPRecord, company: Company, records: ERPRecord[], range: StatementRange = {}, metal: Metal = 'Gold', options?: PrintOptions): Promise<string> {
  return instantStatement(company, customer, `Statement ${customer.code || customer.name}`, options, sheet => buildCustomerStatementPDF(customer, sheet, records, range, metal),
    () => import('./layoutvars').then(m => m.customerStatementVars(customer, records, range, metal)));
}

// A small rack label: the QR code and the name side by side (one above the other on a tall label),
// the name as large as it fits without breaking a word.
function smallRackLabel(doc: jsPDF, qr: string, name: string, { w, h, m }: LabelSize, codes?: CodeLook) {
  const wide = w >= h;
  const side = wide ? Math.min(h - 2 * m, (w - 3 * m) * 0.55) : Math.min(w - 2 * m, (h - 3 * m) * 0.6);
  const [x, y] = wide ? [2 * m + side, m] : [m, 2 * m + side];
  const [boxW, boxH] = [w - m - x, h - m - y];
  drawQR(doc, qr, wide ? m : (w - side) / 2, wide ? (h - side) / 2 : m, side, codes);
  doc.setFont('Inter', 'bold'); doc.setTextColor(0);
  const words = name.split(/\s+/);
  let pt = 61, lines: string[];
  do { doc.setFontSize(--pt); lines = doc.splitTextToSize(name, boxW); } while (pt > 5 && (words.some(word => doc.getTextWidth(word) > boxW) || lines.length * pt * 0.388 > boxH));
  doc.text(lines, x + boxW / 2, y + (boxH - lines.length * pt * 0.388) / 2 + pt * 0.29, { align: 'center', lineHeightFactor: 1.1 });
}

/** A product label made under Generate barcodes (ProductLabels.svelte): its QR code (the product's code with what the label holds,
 * scan.ts labelCode), the name, a few short lines (touch, weights, size, box) and an optional symbol, text or a small image, in
 * the top corner. copies: how many of it print. */
export interface ProductLabelSpec { qr: string; name: string; lines: string[]; symbol?: { text?: string; image?: string }; copies: number }

/** Product labels at the label size (Settings → Printing, per browser), one label a page, each as many times as its copies. On a
 * wide label the QR code sits left and the text beside it; on a tall one the QR code is on top. Text shrinks until it fits. */
async function drawProductLabelsPDFPages(labels: ProductLabelSpec[], label: LabelSize, fonts?: PDFFonts): Promise<Printable> {
  const size: [number, number] = [label.w, label.h], orientation = label.w > label.h ? 'landscape' : 'portrait';
  const doc = withFonts(new jsPDF({ unit: 'mm', format: size, orientation, compress: true, putOnlyUsedFonts: true }), fonts || await loadFonts());
  doc.setProperties({ title: 'Product labels', creator: 'AnnexOne' });
  const { w, h, m } = label, wide = w >= h;
  const pages = labels.flatMap(l => Array.from({ length: Math.max(1, Math.min(500, Math.round(l.copies) || 1)) }, () => l));
  for (const [i, l] of pages.entries()) {
    if (i) doc.addPage(size, orientation);
    const side = wide ? Math.min(h - 2 * m, (w - 3 * m) * 0.45) : Math.min(w - 2 * m, (h - 3 * m) * 0.55);
    drawQR(doc, l.qr, wide ? m : (w - side) / 2, wide ? (h - side) / 2 : m, side);
    const x = wide ? 2 * m + side : m, top = wide ? m : 2 * m + side, boxW = w - m - x, boxH = h - m - top;
    // The symbol takes the top right corner of the text box: an image as a square, or short bold text.
    const sym = l.symbol?.image || l.symbol?.text ? Math.min(boxH * 0.4, boxW * 0.3, 8) : 0;
    if (l.symbol?.image) { try { doc.addImage(l.symbol.image, 'PNG', x + boxW - sym, top, sym, sym); } catch { /* an image jsPDF cannot read prints none */ } }
    else if (l.symbol?.text) { doc.setFont('Inter', 'bold'); doc.setTextColor(0); let pt = 12; do doc.setFontSize(--pt); while (pt > 4 && doc.getTextWidth(safeText(l.symbol.text)) > sym * 1.6); doc.text(safeText(l.symbol.text), x + boxW, top + pt * 0.33, { align: 'right' }); }
    // The name in bold (two lines at most) over the lines, one each; both shrink together until everything fits the box.
    const name = safeText(l.name), lines = l.lines.map(safeText).filter(Boolean);
    let pt = 13, nameLines: string[] = [], rows: string[] = [];
    for (; pt > 4; pt -= 0.5) {
      doc.setFont('Inter', 'bold'); doc.setFontSize(pt); nameLines = doc.splitTextToSize(name, boxW - (sym ? sym + 0.8 : 0)).slice(0, 2);
      doc.setFont('Inter', 'normal'); doc.setFontSize(pt * 0.82); rows = lines; // a line never breaks: a code split in two reads wrong
      const tall = nameLines.length * pt * 0.42 + rows.length * pt * 0.82 * 0.42;
      if (tall <= boxH && rows.every(r => doc.getTextWidth(r) <= boxW + 0.1)) break;
    }
    let y = top + pt * 0.33;
    const at = wide ? x : w / 2, align = wide ? 'left' : 'center';
    doc.setTextColor(0); doc.setFont('Inter', 'bold'); doc.setFontSize(pt);
    for (const t of nameLines) { doc.text(t, at, y, { align }); y += pt * 0.42; }
    doc.setFont('Inter', 'normal'); doc.setFontSize(pt * 0.82);
    for (const t of rows) { doc.text(t, at, y, { align }); y += pt * 0.82 * 0.42; }
  }
  return { document: doc, filename: fileName(`labels-${todayFormat.format(new Date())}`) };
}

/** Rack labels at the size in Settings, one rack per page like the printed ones. A big label (4 × 6 inch, 101.6 × 152.4 mm,
 * by default) has the name large, its QR code, and every product on it with its touches and weight; a small one has the QR code and the name. */
async function drawRackSheetsPDFPages(racks: ERPRecord[], records: ERPRecord[], fonts?: PDFFonts, label: LabelSize = { w: 101.6, h: 152.4, m: 6 }, codes?: CodeLook) {
  const size: [number, number] = [label.w, label.h];
  const pad = label.m;
  const orientation = label.w > label.h ? 'landscape' : 'portrait';
  const doc = withFonts(new jsPDF({ unit: 'mm', format: size, orientation, compress: true, putOnlyUsedFonts: true }), fonts || await loadFonts());
  doc.setProperties({ title: safeText(racks.length === 1 ? `Rack ${racks[0].name}` : 'Rack labels'), creator: 'AnnexOne' });
  // Products by id, so each rack's lines find their metal at once.
  const products = new Map(records.filter(p => p.kind === 'products').map(p => [p.id, p]));
  for (const [i, r] of racks.entries()) {
    if (i) doc.addPage(size, orientation);
    const qr = r.qrCode || r.code;
    if (!fullRackLabel(label)) { smallRackLabel(doc, qr, safeText(r.name), label, codes); continue; }
    // An imitation metal's lines have no touch (0): they list their pieces instead.
    const byProduct = new Map<string, { name: string; touches: string[]; weight: number; pieces: number }>();
    for (const item of r.rackItems) {
      const row = byProduct.get(item.productId) ?? { name: item.productName, touches: [], weight: 0, pieces: 0 };
      if (item.touchBps) row.touches.push(pct(item.touchBps));
      row.weight += item.weightMg; row.pieces += item.pieces ?? 0; byProduct.set(item.productId, row);
    }
    doc.setFont('Inter', 'bold'); doc.setTextColor(0);
    let fontSize = 30;
    let name = doc.setFontSize(fontSize).splitTextToSize(safeText(r.name), size[0] - 2 * pad);
    while (name.length > 2 && fontSize > 16) name = doc.setFontSize(fontSize -= 4).splitTextToSize(safeText(r.name), size[0] - 2 * pad);
    doc.text(name.slice(0, 3), size[0] / 2, pad + fontSize * 0.3, { align: 'center', lineHeightFactor: 1.05 });
    let y = pad + fontSize * 0.36 * Math.min(name.length, 3) + 3;
    const qrSide = byProduct.size > 8 ? 42 : 54;
    drawQR(doc, qr, (size[0] - qrSide) / 2, y, qrSide, codes);
    y += qrSide + 4.5;
    doc.setFontSize(11); doc.text(safeText(r.qrCode || r.code), size[0] / 2, y, { align: 'center' });
    y += 4;
    doc.setLineWidth(.6); doc.line(pad, y, size[0] - pad, y);
    doc.setFontSize(10);
    doc.text(`${byProduct.size} product${byProduct.size === 1 ? '' : 's'}`, pad, y + 5);
    doc.text(`${r.boxWeightMg ? `Box ${weight(r.boxWeightMg)} g · ` : ''}Total ${weight(r.weightMg)} g`, size[0] - pad, y + 5, { align: 'right' });
    // A rack keeps products of its own metal alone, so a product that was not given has the rack's.
    const metalOf = (id: string) => products.get(id)?.metal || r.metal;
    const rows = [...byProduct.entries()].map(([id, p]) => [safeText(`${p.name}${metalOf(id) ? ` (${metalOf(id)})` : ''}\n${p.touches.length ? p.touches.join(', ') : `${p.pieces} pcs`}`), `${weight(p.weight)} g`]);
    autoTable(doc, {
      startY: y + 8, theme: 'plain', margin: { left: pad, right: pad, top: pad, bottom: pad }, head: [['Product type · purity', 'Weight']],
      body: rows.length ? rows : [[{ content: 'Empty rack', colSpan: 2 }]],
      styles: { font: 'Inter', fontSize: byProduct.size > 8 ? 7 : 8, textColor: 0, cellPadding: { top: 1, right: 0, bottom: 1, left: 0 }, lineColor: 150, lineWidth: { bottom: .2 }, valign: 'top' },
      headStyles: { font: 'Inter', fontStyle: 'bold', fontSize: 7.5, lineColor: 0, lineWidth: { bottom: .3 } },
      columnStyles: { 1: { cellWidth: 26 } },
      didParseCell: ({ column, cell }) => { if (column.index === 1) cell.styles.halign = 'right'; },
    });
  }
  return { document: doc, filename: fileName(racks.length === 1 ? `Rack-${racks[0].name || racks[0].code}` : `Rack-labels-${racks.length}`) };
}

export async function exportRackSheetsPDF(racks: ERPRecord[], records: ERPRecord[], label: LabelSize) {
  if (!racks.length) return;
  const result = await buildRackSheetsPDF(racks, records, undefined, label, pdfCodeLook());
  savePDF(result.document, result.filename);
}

/** Statements and reports lie on the statements' sheet (Settings → Printing → Statements: A4 portrait unless changed there, or
 * as the Instant Print window chose), never the bills'. A statement prints once a sheet; two a sheet puts it twice side by side. */
const statementCopies = (company: Company) => printOf(company).perPage === 2 ? ['', ''] : [''];
// A report (low stock, cost estimates) on the statements' sheet, once a sheet.
const reportSheet = (company: Company): Company => { const sheet = statementSheet(company); return { ...sheet, print: { ...printOf(sheet), perPage: 1 } }; };

/** A customer statement in two parts, invoices then payments, each with its totals, after the balances. Detailed (range.detail)
 * lists in each part every entry with its products, tax and payment rows, and the account's fine and amount after it.
 * `settled`: the period that settlement closed (see buildSettlementPDF). */
async function drawCustomerStatementPDFPages(customer: ERPRecord, company: Company, records: ERPRecord[], range: StatementRange = {}, metal: Metal = 'Gold', demo = false, fonts?: PDFFonts, settled?: Settlement) {
  company = statementSheet(forPage(company, 'statement'));
  const statement = buildCustomerStatement(customer.id, records, range, metal);
  const { invoices, payments } = statementParts(statement);
  // An imitation metal has no fine, so its statement leaves the fine rows and columns out.
  const fineShown = !isImitation(settingsOf(company), metal);
  const show = new Set(printOf(company).show);
  const period = settled ? `Up to the settlement of ${date(settled.date)}` : `${range.from ? date(range.from) : 'Beginning of records'} to ${range.to ? date(range.to) : 'Latest recorded activity'}`;
  const document = await render(company, settled ? 'SETTLED STATEMENT' : range.detail ? 'DETAILED STATEMENT' : 'CUSTOMER STATEMENT', settled?.code || customer.code, settled ? `Settled ${date(settled.date)}` : 'ACCOUNT ACTIVITY', demo, fonts, statementCopies(company), ({ table, top, f, gap, w, sign }) => {
    let y = table({ startY: top, head: [['CUSTOMER', 'STATEMENT PERIOD']], body: [[partyLines(customer, customer.name, show), `${period}\nCurrency: INR\nIssued invoices and completed payments`]], columnStyles: { 0: { cellWidth: w(100) }, 1: { cellWidth: w(76) } } });
    y = table({ startY: y + gap(8), head: [['Opening balance', 'Invoices (net)', 'Payments (net)', 'Closing balance']],
      body: [[owedText(statement.openingPaise, amount), amount(invoices.debitPaise - invoices.creditPaise), amount(payments.creditPaise - payments.debitPaise), owedText(statement.closingPaise, amount)],
        ...(fineShown ? [[`Fine ${owedText(statement.openingFine, weight)}`, `Fine ${signedWeight(invoices.fineMg)}`, `Fine ${signedWeight(payments.fineMg)}`, `Fine ${owedText(statement.closingFine, weight)}`]] : [])],
      styles: { fontSize: f(10), fontStyle: 'bold', textColor: 30, cellPadding: gap(3.5), fillColor: 249 },
      didParseCell: ({ section, row, cell }) => { if (section === 'body' && row.index === 1) { cell.styles.fontSize = f(8.5); cell.styles.fontStyle = 'normal'; } },
      columnStyles: { 0: { cellWidth: w(44) }, 1: { cellWidth: w(44) }, 2: { cellWidth: w(44) }, 3: { cellWidth: w(44) } }, pageBreak: 'avoid',
    });
    // Part 1 lists the invoices and part 2 the payments, each with its own total row.
    const part = (titleText: string, rows: typeof invoices, empty: string) => {
      // Without fine, the description takes the fine column's room.
      const cut = (row: string[]) => fineShown ? row : row.filter((_, i) => i !== 2);
      const body = rows.entries.map(e => cut([date(e.date), `${safeText(e.reference)}\n${safeText(e.description)}`, signedWeight(e.fineMg), e.debitPaise ? amount(e.debitPaise) : '-', e.creditPaise ? amount(e.creditPaise) : '-']));
      const cols = fineShown ? 5 : 4;
      y = table({ startY: y + gap(10), head: [[{ content: titleText, colSpan: cols, styles: { fontSize: f(9.5), fillColor: 255, lineWidth: 0 } }], cut(['Date', 'Reference / description', `Fine ${metal.toLowerCase()} (g)`, 'Debit (INR)', 'Credit (INR)'])],
        body: body.length ? [...body, cut(['', 'Total', signedWeight(rows.fineMg), amount(rows.debitPaise), amount(rows.creditPaise)])] : [[{ content: empty, colSpan: cols, styles: { halign: 'center', textColor: 100, cellPadding: gap(6) } }]],
        columnStyles: fineShown ? { 0: { cellWidth: w(24) }, 1: { cellWidth: w(62) }, 2: { cellWidth: w(30), halign: 'right' }, 3: { cellWidth: w(30), halign: 'right' }, 4: { cellWidth: w(30), halign: 'right' } } : { 0: { cellWidth: w(24) }, 1: { cellWidth: w(92) }, 2: { cellWidth: w(30), halign: 'right' }, 3: { cellWidth: w(30), halign: 'right' } },
        styles: { fontSize: f(8.4), textColor: 40, cellPadding: gap(3) },
        didParseCell: ({ section, row, cell }) => { if (section === 'body' && body.length && row.index === body.length) { cell.styles.fontStyle = 'bold'; cell.styles.fillColor = 245; } },
      });
    };
    // A detailed part: every entry with what is in it, and the whole account's balance after it. A plus adds to what the customer owes.
    // The first part opens with the balance before the period and the last one ends with the balance after it.
    const detailed = (titleText: string, rows: typeof invoices, empty: string, place: 'first' | 'last') => {
      const unit = unitOf(settingsOf(company), metal);
      // The tables here print figures without ₹, and the entry's own row stands out from the rows under it.
      const plain = (text: string) => safeText(text).replaceAll('₹', '').replaceAll('×', 'x');
      const signed = (paise: number) => paise ? `${paise > 0 ? '+' : '-'}${amount(Math.abs(paise))}` : '-';
      const balance = (fineMg: number, paise: number) => fineShown ? `Fine ${owedText(fineMg, weight)}\n${owedText(paise, amount)}` : owedText(paise, amount);
      // Without fine, the particulars take the room of the touch and fine columns.
      const cut = <T,>(row: T[]) => fineShown ? row : row.filter((_, i) => i !== 2 && i !== 3);
      // A rate a kg is longer: it takes 2 mm of the name's column, and its unit stands close, so the two are not broken apart.
      const wide = rateUnits.g === 'kg' || rateUnits[unit] === 'kg' ? 2 : 0, widths = cut([(fineShown ? 45 : 84) - wide, 18, 21, 19, 24 + wide, 24, 25]);
      const strong = new Set<number>(), body: string[][] = [];
      const entry = (row: string[]) => { strong.add(body.length); body.push(cut(row)); };
      if (place === 'first') entry([range.from ? `Opening balance\n${date(range.from)}` : 'Opening balance', '', '', '', '', '', balance(statement.openingFine, statement.openingPaise)]);
      if (!rows.entries.length) body.push(cut([empty, '', '', '', '', '', '']));
      for (const e of rows.entries) {
        entry([`${safeText(e.reference)}  ·  ${date(e.date)}\n${safeText(e.description)}`, '', '', signedWeight(e.fineMg), '', signed(e.debitPaise - e.creditPaise), balance(e.fineBalanceMg, e.balancePaise)]);
        for (const l of statementLines(e, rateUnits[unit], rateUnits.g)) body.push(cut([`${plain(l.name)}${l.note ? `\n${plain(l.note)}` : ''}`, [l.weightMg ? weight(l.weightMg) : '', l.pieces ? `${l.pieces} pc` : ''].filter(Boolean).join('\n'), l.touch, l.fineMg ? signedWeight(l.fineMg) : '', plain(l.rate).replaceAll(' / kg', '/kg'), l.paise ? signed(l.paise) : '', '']));
      }
      if (rows.entries.length) entry(['Total', '', '', signedWeight(rows.fineMg), '', signed(rows.debitPaise - rows.creditPaise), '']);
      if (place === 'last') entry([`Closing balance${range.to ? `\n${date(range.to)}` : ''}`, '', '', '', '', '', balance(statement.closingFine, statement.closingPaise)]);
      y = table({ startY: y + gap(10), head: [[{ content: titleText, colSpan: widths.length, styles: { fontSize: f(9.5), fillColor: 255, lineWidth: 0 } }], cut(['Particulars', 'Net weight (g)', 'Purity + wstg', `Fine ${metal.toLowerCase()} (g)`, 'Rate (INR)', 'Amount (INR)', 'Balance'])], body,
        columnStyles: Object.fromEntries(widths.map((mm, i) => [i, { cellWidth: w(mm), halign: i ? 'right' as const : 'left' as const }])),
        styles: { fontSize: f(7.4), textColor: 70, cellPadding: { top: gap(1.7), right: 1.6, bottom: gap(1.7), left: 1.6 } },
        didParseCell: ({ section, row, column, cell }) => {
          if (section === 'head') { if (column.index) cell.styles.halign = 'right'; return; }
          if (strong.has(row.index)) { cell.styles.fontStyle = 'bold'; cell.styles.textColor = 25; cell.styles.fillColor = 246; }
          else if (!column.index) cell.styles.cellPadding = { top: gap(1.7), right: 1.6, bottom: gap(1.7), left: 5 };
        },
      });
    };
    const parts = [['PART 1 - INVOICES', invoices, 'No issued invoices in the selected period.', 'first'], ['PART 2 - PAYMENTS', payments, 'No payments in the selected period.', 'last']] as const;
    for (const [titleText, rows, empty, place] of parts) if (range.detail) detailed(titleText, rows, empty, place); else part(titleText, rows, empty);
    y = table({ startY: y + gap(8), body: [[`Dr: payable by the customer; Cr: owed to the customer. Draft invoices and estimates are excluded. The opening balance includes the opening amount and everything before the start date. ${range.detail ? 'A balance is the whole account\'s after that entry, invoices and payments together. ' : ''}${fineShown ? `Amounts and fine are for ${metal.toLowerCase()}.` : `Amounts are for ${metal.toLowerCase()}.`}`]],
      styles: { fontSize: f(8.5), textColor: 80, cellPadding: gap(3), lineWidth: 0 }, pageBreak: 'avoid' });
    sign(y);
  });
  return { document, filename: fileName(`${range.detail ? 'Detailed-statement' : 'Statement'}-${settled?.code || customer.code || customer.id}${range.from ? `-${range.from}` : ''}${range.to ? `-${range.to}` : ''}`) };
}

export async function exportCustomerStatementPDF(customer: ERPRecord, company: Company, records: ERPRecord[], range: StatementRange = {}, metal: Metal = 'Gold', demo = false) {
  const result = await buildCustomerStatementPDF(customer, forPDF(company), records, range, metal, demo);
  savePDF(result.document, result.filename);
}

/** An employee's statement for a period: the balances, their work added up template by template, then every work and work payment in
 * date order with the running balance. A work's line names its template and work and gives its figures in one line (weights, pieces
 * × rate) without its products, which can run to many lines and are on the work's own page. `settled`: the period that settlement
 * closed (see buildSettlementPDF). */
async function drawEmployeeStatementPDFPages(employee: ERPRecord, company: Company, records: ERPRecord[], range: StatementRange = {}, demo = false, fonts?: PDFFonts, settled?: Settlement) {
  company = statementSheet(forPage(company, 'employee'));
  const s = buildEmployeeStatement(employee, records, company, range);
  const show = new Set(printOf(company).show);
  const owed = (v: number) => owedText(v, amount);
  const period = settled ? `Up to the settlement of ${date(settled.date)}` : `${range.from ? date(range.from) : 'Since the last settlement'} to ${range.to ? date(range.to) : 'the latest entry'}`;
  const document = await render(company, settled ? 'SETTLED WORK STATEMENT' : 'EMPLOYEE STATEMENT', settled?.code || employee.code, settled ? `Settled ${date(settled.date)}` : 'ACCOUNT ACTIVITY', demo, fonts, statementCopies(company), ({ table, top, f, gap, w, sign }) => {
    const title = (content: string, colSpan: number): CellInput => ({ content, colSpan, styles: { fontSize: f(9.5), fillColor: 255, lineWidth: 0 } });
    // The total row of a table stands out.
    const total = (row: number, data: CellHookData) => { if (data.section === 'body' && data.row.index === row) { data.cell.styles.fontStyle = 'bold'; data.cell.styles.fillColor = 245; } };
    let y = table({ startY: top, head: [['EMPLOYEE', 'STATEMENT PERIOD']], body: [[partyLines(employee, employee.name, show), `${period}\nCurrency: INR\nWorks and work payments`]], columnStyles: { 0: { cellWidth: w(100) }, 1: { cellWidth: w(76) } } });
    y = table({ startY: y + gap(8), head: [['Opening balance', 'Work done', 'Paid', 'Closing balance']], pageBreak: 'avoid',
      body: [[owed(s.openingPaise), amount(s.workPaise), amount(s.paidPaise), owed(s.closingPaise)],
        [range.from ? `Before ${date(range.from)}` : settled ? 'When the period opened' : 'At the last settlement', `${plural(s.works, 'work')}${s.open ? `, ${s.open} unfinished` : ''}`, plural(s.wages, 'payment'), s.closingPaise < 0 ? 'Owed to the employee' : s.closingPaise > 0 ? 'Advance with the employee' : 'Nothing due']],
      styles: { fontSize: f(10), fontStyle: 'bold', textColor: 30, cellPadding: gap(3.5), fillColor: 249 },
      didParseCell: ({ section, row, cell }) => { if (section === 'body' && row.index === 1) { cell.styles.fontSize = f(7.8); cell.styles.fontStyle = 'normal'; cell.styles.textColor = 90; } },
      columnStyles: { 0: { cellWidth: w(44) }, 1: { cellWidth: w(44) }, 2: { cellWidth: w(44) }, 3: { cellWidth: w(44) } } });
    if (s.openingFine || s.fineMg || s.paidFineMg || s.closingFine) {
      const owedWeight = (v: number) => owedText(v, weight);
      y = table({ startY: y + gap(4), head: [['Opening weight (g)', 'Difference weight (g)', 'Paid weight (g)', 'Closing weight (g)']], pageBreak: 'avoid',
        body: [[owedWeight(s.openingFine), weight(s.fineMg), weight(s.paidFineMg), owedWeight(s.closingFine)],
          [range.from ? `Before ${date(range.from)}` : settled ? 'When the period opened' : 'At the last settlement', 'From difference + rate works', 'Removed by payments', s.closingFine > 0 ? 'With the employee' : s.closingFine < 0 ? 'Returned extra' : 'Nil']],
        styles: { fontSize: f(10), fontStyle: 'bold', textColor: 30, cellPadding: gap(3.5), fillColor: 249 },
        didParseCell: ({ section, row, cell }) => { if (section === 'body' && row.index === 1) { cell.styles.fontSize = f(7.8); cell.styles.fontStyle = 'normal'; cell.styles.textColor = 90; } },
        columnStyles: { 0: { cellWidth: w(44) }, 1: { cellWidth: w(44) }, 2: { cellWidth: w(44) }, 3: { cellWidth: w(44) } } });
    }
    // Their work added up: a row a template, then the total.
    if (s.templates.length) {
      const figures = (x: { works: number; open: number; weightMg: number; netMg: number; pieces: number }, paise: number) => [`${countFormat.format(x.works)}${x.open ? ` (${x.open} unfinished)` : ''}`, weight(x.weightMg), x.netMg ? weight(x.netMg) : '-', x.pieces ? countFormat.format(x.pieces) : '-', amount(paise)];
      y = table({ startY: y + gap(10), head: [[title('WORK BY TEMPLATE', 6)], ['Template', 'Works', 'Weight (g)', 'Net (g)', 'Pieces', 'Amount (INR)']],
        body: [...s.templates.map(t => [safeText(t.name), ...figures(t, t.amountPaise)]), ['Total', ...figures(s, s.workPaise)]],
        columnStyles: { 0: { cellWidth: w(52) }, 1: { cellWidth: w(26), halign: 'right' }, 2: { cellWidth: w(26), halign: 'right' }, 3: { cellWidth: w(24), halign: 'right' }, 4: { cellWidth: w(20), halign: 'right' }, 5: { cellWidth: w(28), halign: 'right' } },
        styles: { fontSize: f(8.4), textColor: 40, cellPadding: gap(3) },
        didParseCell: data => { if (data.section === 'head' && data.row.index === 1 && data.column.index) data.cell.styles.halign = 'right'; total(s.templates.length, data); } });
    }
    // The account: the opening, each work (what it earned) and payment with the balance after it, and the closing.
    const billed = (e: { netMg: number; weightMg: number }) => e.netMg || e.weightMg;
    const lines = s.entries.map(e => [date(e.date),
      safeText(`${e.reference}  ${e.title}${e.name ? ` · ${e.name}` : ''}${e.open ? '  (unfinished)' : ''}${e.kind === 'work' && workDetail(e.record, workLine) ? `\n${workDetail(e.record, workLine)}` : e.kind === 'wage' && wageNote(e.record) ? `\n${wageNote(e.record, v => `${weight(v)} g`, v => `INR ${amount(v)}`, v => `INR ${gramRate(v)}${rateUnits.g === 'kg' ? ' / kg' : ''}`)}` : ''}`),
      e.kind === 'work' && billed(e) ? weight(billed(e)) : '-', e.pieces ? countFormat.format(e.pieces) : '-',
      e.kind === 'wage' ? '-' : e.open && !e.workPaise ? 'Unfinished' : amount(e.workPaise), e.kind === 'wage' ? amount(e.paidPaise) : '-', owed(e.balancePaise)]);
    const weightTotal = s.entries.reduce((t, e) => t + (e.kind === 'work' ? billed(e) : 0), 0);
    y = table({ startY: y + gap(10), head: [[title('ACCOUNT', 7)], ['Date', 'Reference / particulars', 'Weight (g)', 'Pieces', 'Work (INR)', 'Paid (INR)', 'Balance (INR)']],
      body: [['', 'Opening balance', '', '', '', '', owed(s.openingPaise)], ...(lines.length ? lines : [['', { content: 'No works or work payments in this period.', colSpan: 5, styles: { textColor: 100 } }, '']]),
        ['', 'Total', weightTotal ? weight(weightTotal) : '-', s.pieces ? countFormat.format(s.pieces) : '-', amount(s.workPaise), amount(s.paidPaise), owed(s.closingPaise)]],
      columnStyles: { 0: { cellWidth: w(21) }, 1: { cellWidth: w(57) }, 2: { cellWidth: w(19), halign: 'right' }, 3: { cellWidth: w(13), halign: 'right' }, 4: { cellWidth: w(21), halign: 'right' }, 5: { cellWidth: w(20), halign: 'right' }, 6: { cellWidth: w(25), halign: 'right' } },
      styles: { fontSize: f(7.9), textColor: 40, cellPadding: gap(2.6) },
      didParseCell: data => { if (data.section === 'head' && data.row.index === 1 && data.column.index > 1) data.cell.styles.halign = 'right'; if (data.section === 'body' && data.row.index === 0) data.cell.styles.fontStyle = 'bold'; total((lines.length || 1) + 1, data); } });
    y = table({ startY: y + gap(8), body: [['Cr: owed to the employee; Dr: an advance, payable by the employee. Weight is the net weight a work is paid on, else the weight given. Unfinished works (given out, not back yet) carry no amount until their net weight or pieces are filled in.']],
      styles: { fontSize: f(8.2), textColor: 80, cellPadding: gap(3), lineWidth: 0 }, pageBreak: 'avoid' });
    sign(y);
  });
  const span = [range.from, range.to].filter(Boolean).join('-to-');
  return { document, filename: fileName(`Statement-${settled?.code || employee.code || employee.id}${span ? `-${span}` : ''}`) };
}

export async function exportEmployeeStatementPDF(employee: ERPRecord, company: Company, records: ERPRecord[], range: StatementRange = {}) {
  const result = await buildEmployeeStatementPDF(employee, forPDF(company), records, range);
  savePDF(result.document, result.filename);
}

export async function printEmployeeStatementPDF(employee: ERPRecord, company: Company, records: ERPRecord[], range: StatementRange = {}) {
  await printDocument(() => buildEmployeeStatementPDF(employee, company, records, range));
}

export async function instantEmployeeStatement(employee: ERPRecord, company: Company, records: ERPRecord[], range: StatementRange = {}, options?: PrintOptions): Promise<string> {
  return instantStatement(company, employee, `Statement ${employee.code || employee.name}`, options, sheet => buildEmployeeStatementPDF(employee, sheet, records, range),
    () => import('./layoutvars').then(m => m.employeeStatementVars(employee, records, company, range)));
}

/** What a settlement closed: the party as it stood when the period opened, with the documents closed, as its usual statement. */
async function drawSettlementPDFPages(s: Settlement, party: ERPRecord, docs: ERPRecord[], company: Company, metal: Metal = 'Gold', demo = false, fonts?: PDFFonts) {
  const opened = { ...party, openingPaise: s.openingPaise, openingFineGoldMg: s.openingFineGoldMg, openingFineSilverMg: s.openingFineSilverMg, openingFine: s.openingFine, openingAmounts: s.openingAmounts };
  return party.kind === 'employees' ? buildEmployeeStatementPDF(opened, company, docs, {}, demo, fonts, s) : buildCustomerStatementPDF(opened, company, [opened, ...docs], {}, metal, demo, fonts, s);
}

/** A settled statement printed at once on AnnexOne Desktop, as the Instant Print window chose it. */
export async function instantSettlement(s: Settlement, party: ERPRecord, docs: ERPRecord[], company: Company, metal: Metal = 'Gold', options?: PrintOptions): Promise<string> {
  return instantStatement(company, party, s.code, options, sheet => buildSettlementPDF(s, party, docs, sheet, metal));
}

export async function exportSettlementPDF(s: Settlement, party: ERPRecord, docs: ERPRecord[], company: Company, metal: Metal = 'Gold') {
  const result = await buildSettlementPDF(s, party, docs, forPDF(company), metal);
  savePDF(result.document, result.filename);
}

/** The metal stock ledger of one metal: opening balance, every entry added or removed, running and closing balance. */
async function drawMetalStatementPDFPages(company: Company, records: ERPRecord[], metal: Metal, range: StatementRange = {}, demo = false, fonts?: PDFFonts) {
  company = statementSheet(company);
  const s = buildMetalStatement(records, metal, range);
  const period = `${range.from ? date(range.from) : 'Beginning of records'} to ${range.to ? date(range.to) : 'Latest recorded activity'}`;
  const document = await render(company, 'METAL STOCK STATEMENT', `Fine ${metal.toLowerCase()}`, period, demo, fonts, statementCopies(company), ({ table, top, f, gap, w }) => {
    let y = table({ startY: top, head: [['Opening (g)', 'Added (g)', 'Removed (g)', 'Closing (g)']], body: [[weight(s.openingMg), weight(s.inMg), weight(s.outMg), weight(s.closingMg)]],
      styles: { fontSize: f(11), fontStyle: 'bold', textColor: 30, cellPadding: gap(4), fillColor: 249 }, columnStyles: { 0: { cellWidth: w(44) }, 1: { cellWidth: w(44) }, 2: { cellWidth: w(44) }, 3: { cellWidth: w(44) } }, pageBreak: 'avoid' });
    const rows = s.entries.map(e => [date(e.date), `${safeText(e.name)}\n${safeText(e.reference)} - ${safeText(e.source)}`, e.inMg ? weight(e.inMg) : '-', e.outMg ? weight(e.outMg) : '-', weight(e.balanceMg)]);
    y = table({ startY: y + gap(10), head: [['Date', 'Entry / source', 'Added (g)', 'Removed (g)', 'Balance (g)']],
      body: rows.length ? rows : [[{ content: 'No metal stock entries in the selected period.', colSpan: 5, styles: { halign: 'center', textColor: 100, cellPadding: gap(8) } }]],
      columnStyles: { 0: { cellWidth: w(24) }, 1: { cellWidth: w(68) }, 2: { cellWidth: w(28), halign: 'right' }, 3: { cellWidth: w(28), halign: 'right' }, 4: { cellWidth: w(28), halign: 'right' } },
      styles: { fontSize: f(8.4), textColor: 40, cellPadding: gap(3) } });
    table({ startY: y + gap(8), body: [['Fine payments received add to metal stock and fine paid out removes from it; entries by hand add or remove it directly. Stock checks record what was weighed and move nothing. Deleted entries are reversed and left out.']], styles: { fontSize: f(8.5), textColor: 80, cellPadding: gap(3), lineWidth: 0 }, pageBreak: 'avoid' });
  });
  return { document, filename: fileName(`Metal-stock-${metal}${range.from ? `-${range.from}` : ''}${range.to ? `-${range.to}` : ''}`) };
}

// A priority badge's colour: High red, Medium amber, Low slate.
const priorityTone: Record<Priority, [number, number, number]> = { high: [200, 30, 45], medium: [217, 119, 6], low: [100, 116, 139] };

/** The reorder plan the low stock priorities come from (AnnexOne AI, every product); null when it cannot be worked out, so the
 * statement falls back on how much of each minimum is missing. */
export const lowStockPlan = (metal: Metal) => loadReorder(metal, { lead: 7, cover: 30, service: 95 }, true).catch(() => null);

/** One metal's low stock, group by group as the groups nest (a group's place heads its rows: "Chain / Rope 50-60"), then the products
 * at or under their own minimum. Each row has its priority badge from AnnexOne AI's demand (plan; none: by the gap), the touches it
 * counts, its minimum, what it holds, what is short, and what is already ordered: open purchase orders, tagged ORDERED until filled.
 * plan undefined: worked out here; null: not used. */
async function drawLowStockPDFPages(company: Company, records: ERPRecord[], metal: Metal, plan?: ReorderPlan | null, demo = false, fonts?: PDFFonts) {
  const usePlan = plan === undefined ? await lowStockPlan(metal) : plan;
  const items = new Map<string, ReorderItem>((usePlan?.items ?? []).map(i => [i.id, i]));
  const tree = lowTree(company, records, metal);
  const need = (r: LowRow) => lowNeed(r, usePlan, items);
  const count = (p: Priority) => tree.all.filter(r => need(r).priority === p).length;
  const groupsLow = new Set(tree.all.filter(r => r.view).map(r => r.view!.group.id)).size;
  const today = businessToday();
  const document = await render(reportSheet(company), 'LOW STOCK STATEMENT', `${metal} groups and products`, `As on ${date(today)}`, demo, fonts, [''], ({ doc, table, top, f, gap, w }) => {
    let y = table({ startY: top, head: [['Groups low', 'Products low', 'Already ordered', 'High priority', 'Medium priority', 'Low priority']],
      body: [[String(groupsLow), String(tree.all.length), String(tree.all.filter(r => r.ordered.length).length), String(count('high')), String(count('medium')), String(count('low'))]],
      styles: { fontSize: f(10.5), fontStyle: 'bold', textColor: 30, cellPadding: gap(4), fillColor: 249 }, columnStyles: Object.fromEntries([0, 1, 2, 3, 4, 5].map(i => [i, { cellWidth: w(176 / 6) }])), pageBreak: 'avoid' });
    // A section: its heading, then its rows, the first cell of a product row a coloured badge drawn over the cell, and an ORDERED tag
    // drawn the same way in the last column. A row with a group is that group's heading across the table, its products under it.
    type Row = { group: string } | { row: LowRow; name: string; detail: string };
    const section = (heading: string, rows: Row[]) => {
      const levels = rows.map(r => 'row' in r ? need(r.row).priority : undefined);
      const ordered = rows.map(r => 'row' in r && r.row.ordered.length > 0);
      const badge = (text: string, tone: [number, number, number], x: number, top: number) => {
        doc.setFont('Inter', 'bold'); doc.setFontSize(f(7));
        const pad = f(7) * 0.3528 * 0.7, h = f(7) * 0.3528 * 1.9, bw = doc.getTextWidth(text) + pad * 2;
        doc.setFillColor(...tone); doc.roundedRect(x, top, bw, h, h / 2, h / 2, 'F');
        doc.setTextColor(255); doc.text(text, x + pad, top + h / 2, { baseline: 'middle' });
        doc.setFont('Inter', 'normal'); doc.setTextColor(40);
        return h;
      };
      y = table({ startY: y + gap(10), head: [[{ content: heading, colSpan: 7, styles: { fontSize: f(9.5), fillColor: 255, lineWidth: 0 } }], ['Priority', 'Product', 'Purities it counts (g)', 'Minimum (g)', 'In stock (g)', 'Short (g)', 'Ordered']],
        body: rows.map((r, i) => {
          if ('group' in r) return [{ content: safeText(r.group), colSpan: 7, styles: { fontStyle: 'bold', fillColor: 245, textColor: 30 } }];
          const n = need(r.row), x = r.row;
          return [`${priorityLabels[levels[i]!].toUpperCase()}\n\n${safeText(needWords(n, mg => `${weight(mg)} g`))}`, safeText(r.name), safeText(r.detail), weight(x.min), weight(x.held), `${weight(x.min - x.held)}\n${Math.round(shortShare(x.held, x.min) * 100)}% short`,
            x.ordered.length ? `ORDERED\n\n${safeText(x.ordered.map(o => `${o.code} ${weight(o.weightMg)} g${o.touchBps ? ` at ${pct(o.touchBps)}${o.touchToBps ? ` - ${pct(o.touchToBps)}` : ''}` : ''} - ${o.party}${o.dueDate ? `, due ${date(o.dueDate)}` : ''}`).join('\n'))}` : '-'];
        }),
        columnStyles: { 0: { cellWidth: w(25) }, 1: { cellWidth: w(31) }, 2: { cellWidth: w(36) }, 3: { cellWidth: w(18), halign: 'right' }, 4: { cellWidth: w(18), halign: 'right' }, 5: { cellWidth: w(18), halign: 'right' }, 6: { cellWidth: w(30) } },
        styles: { fontSize: f(7.8), textColor: 40, cellPadding: gap(2.6) },
        didParseCell: data => {
          if (data.section === 'head' && data.row.index === 1 && data.column.index > 2 && data.column.index < 6) data.cell.styles.halign = 'right';
          if (data.section === 'body' && ((data.column.index === 0 && levels[data.row.index]) || (data.column.index === 6 && ordered[data.row.index]))) data.cell.styles.fontSize = f(6.6);
        },
        // The badge takes the place of the first line of the cell (PRIORITY or ORDERED); the line under it stays.
        willDrawCell: data => { if (data.section === 'body' && ((data.column.index === 0 && levels[data.row.index]) || (data.column.index === 6 && ordered[data.row.index]))) data.cell.text = data.cell.text.slice(1); },
        didDrawCell: data => {
          if (data.section !== 'body') return;
          const x = data.cell.x + data.cell.padding('left'), top = data.cell.y + data.cell.padding('top');
          const level = levels[data.row.index];
          if (data.column.index === 0 && level) badge(priorityLabels[level].toUpperCase(), priorityTone[level], x, top);
          if (data.column.index === 6 && ordered[data.row.index]) badge('ORDERED', [29, 78, 216], x, top);
        } });
    };
    // A product's stock lines: "50.50% 2.000, 52.54% 1.500".
    const lines = (stocks: { touchBps: number; weightMg: number }[], none: string) => stocks.map(x => x.touchBps ? `${pct(x.touchBps)} ${weight(x.weightMg)}` : weight(x.weightMg)).join(', ') || none;
    const productRow = (r: LowRow) => ({ row: r, name: `${r.product.name}${r.product.code ? `\n${r.product.code}` : ''}`, detail: lines(r.stocks, r.view ? 'No stock it counts' : 'No stock') });
    // Each top group a section; inside it, each group with low products a heading row (its place, what it counts) and its rows.
    const rowsOf = (g: LowGroup): Row[] => [
      ...(g.rows.length ? [{ group: `${g.view.path} - ${viewRange(g.view)} - ${g.rows.length} of ${plural(g.view.members.length, 'product')} low` }, ...byNeed(g.rows, need).map(productRow)] : []),
      ...((g?.kids ?? []).flatMap(rowsOf))];
    for (const g of (tree?.groups ?? [])) section(`${g.view.path.toUpperCase()} - ${plural(g.count, 'product')} low`, rowsOf(g));
    if (tree.own.length) section('PRODUCTS AT OR UNDER THEIR OWN MINIMUM (EVERY PURITY)', byNeed(tree.own, need).map(productRow));
    if (!tree.all.length) y = table({ startY: y + gap(10), body: [[{ content: 'Nothing is at or under its minimum stock.', styles: { halign: 'center', textColor: 100, cellPadding: gap(8) } }]] });
    table({ startY: y + gap(8), body: [[usePlan
      ? `Priority comes from AnnexOne AI's demand forecast: what each product sells a day at the purities its row counts, so the days its stock lasts, against the time an order takes (${Math.round(usePlan.lead.days)} days unless a supplier's own is known). High: runs out before an order would arrive; Medium: within that and ${usePlan.cover} days more; Low: later, or no demand lately. A product never sold is judged by how much of its minimum is missing (half or more High, a fifth or more Medium). ORDERED: on an open purchase order, until it is filled or cancelled.`
      : 'Priority is how much of the minimum is missing: High at half or more, Medium at a fifth or more, Low below that (AnnexOne AI could not be reached). ORDERED: on an open purchase order, until it is filled or cancelled.']],
      styles: { fontSize: f(7.8), textColor: 80, cellPadding: gap(3), lineWidth: 0 }, pageBreak: 'avoid' });
  });
  return { document, filename: fileName(`Low-stock-${metal}-${today}`) };
}

export async function exportLowStockPDF(company: Company, records: ERPRecord[], metal: Metal, plan?: ReorderPlan | null) {
  const result = await buildLowStockPDF(forPDF(company), records, metal, plan);
  savePDF(result.document, result.filename);
}

/** An order slip for the party it goes to: what to make or send, without prices. Each line shows its name (the one the party knows the
 * product by when changed, else the product's own with its code), the touch range asked for (gold, silver and every metal with touch),
 * the required weight, pieces (when any line or the metal counts them) and the comment for them; then the total, the notes and the
 * signature. It prints on the invoices' sheet, one a page. */
async function drawOrderSlipPDFPages(order: ERPRecord, company: Company, records: ERPRecord[], demo = false, fonts?: PDFFonts) {
  company = forPage(company, 'orders');
  const settings = printOf(company), show = new Set(settings.show);
  const party = records.find(r => r.kind === 'customers' && r.id === order.customerId);
  const products = new Map(records.filter(r => r.kind === 'products').map(p => [p.id, p]));
  const imitation = isImitation(settingsOf(company), order.metal);
  const document = await render({ ...company, print: { ...settings, perPage: 1 } }, 'ORDER SLIP', order.code, order.dueDate ? `Wanted by ${date(order.dueDate)}` : `Ordered ${date(order.date)}`, demo, fonts, [''], ({ table, top, f, gap, w, sign }) => {
    let y = table({ startY: top, head: [[order.type === 'purchase' ? 'ORDER TO' : 'ORDER FOR', 'ORDER']],
      body: [[partyLines(party, order.customerName, show), [`Order: ${order.code}`, `Date: ${date(order.date)}`, order.dueDate ? `Wanted by: ${date(order.dueDate)}` : '', `Metal: ${order.metal}`].filter(Boolean).join('\n')]],
      columnStyles: { 0: { cellWidth: w(100) }, 1: { cellWidth: w(76) } } });
    const total = order.lines.reduce((t, l) => t + l.weightMg, 0), pieces = order.lines.reduce((t, l) => t + (l.pieces || 0), 0);
    const counted = imitation || pieces > 0, numeric = ['Required weight (g)', 'Pieces'];
    const head = ['#', 'Name', ...(imitation ? [] : ['Purity']), 'Required weight (g)', ...(counted ? ['Pieces'] : []), 'Comment'];
    const body = order.lines.map((l, i) => {
      const own = products.get(l.productId);
      const name = l.label ? l.label : `${l.description || own?.name || 'Item'}${own?.code ? `\n${own.code}` : ''}`;
      return [String(i + 1), safeText(name), ...(imitation ? [] : [l.touchBps ? `${pct(l.touchBps)}${l.touchToBps ? ` - ${pct(l.touchToBps)}` : ''}` : '-']), weight(l.weightMg), ...(counted ? [l.pieces ? countFormat.format(l.pieces) : '-'] : []), safeText(l.note || '-')];
    });
    const widths = imitation ? [10, 60, 30, 18, 58] : counted ? [10, 46, 30, 30, 16, 44] : [10, 54, 30, 30, 52];
    y = table({ startY: y + gap(9), head: [head], body: [...body, ['', 'Total', ...(imitation ? [] : ['']), weight(total), ...(counted ? [pieces ? countFormat.format(pieces) : '-'] : []), '']],
      styles: { fontSize: f(9), cellPadding: { top: gap(3), right: 1.8, bottom: gap(3), left: 1.8 } },
      columnStyles: Object.fromEntries(widths.map((width, i) => [i, { cellWidth: w(width), halign: numeric.includes(head[i]) ? 'right' : 'left' }])),
      didParseCell: ({ section, column, row, cell }) => { if (section === 'head' && numeric.includes(head[column.index])) cell.styles.halign = 'right'; if (section === 'body' && row.index === body.length) { cell.styles.fontStyle = 'bold'; cell.styles.fillColor = 245; } } });
    if (order.notes) y = table({ startY: y + gap(8), head: [['NOTES']], body: [[safeText(order.notes)]], tableWidth: w(176) });
    sign(y);
  });
  return { document, filename: fileName(`Order-slip-${order.code}`) };
}

export async function exportOrderSlipPDF(order: ERPRecord, company: Company, records: ERPRecord[]) {
  const result = await buildOrderSlipPDF(order, forPDF(company), records);
  savePDF(result.document, result.filename);
}

/** Print: the order slip in this browser's print dialog. */
export async function printOrderSlip(order: ERPRecord, company: Company, records: ERPRecord[]) {
  await printDocument(() => buildOrderSlipPDF(order, company, records));
}

/** A delivery slip for a saved invoice or retail bill: the goods handed over, for the party to check and sign. It prints on its own page
 * in Settings → Printing (Delivery slip: sheet, copies, colour, details, signature, footer), which says what it shows: each line's name
 * (HSN and bags when chosen), weight, net weight and pieces always; touch and fine (slipTouch) and rates and amounts (slipRates) only
 * when chosen; then the totals, the notes, the receiver's signature (slipReceiver) and the business's. */
async function drawDeliverySlipPDFPages(record: ERPRecord, company: Company, records: ERPRecord[], demo = false, fonts?: PDFFonts) {
  company = forPage(company, 'delivery');
  const settings = printOf(company), show = new Set(settings.show);
  const retail = record.kind === 'retail';
  const customer = retail ? undefined : records.find(r => r.kind === 'customers' && r.id === record.customerId);
  const imitation = isImitation(settingsOf(company), record.metal);
  const unit = unitOf(settingsOf(company), record.metal);
  const wu = (mg: number) => weightIn(mg, unit);
  const lines = record.lines || [];
  const noWeight = imitation && lines.length > 0 && lines.every(l => !l.weightMg);
  const counted = imitation || lines.some(l => (l.pieces || 0) > 0);
  const touch = show.has('slipTouch') && !imitation, rates = show.has('slipRates');
  // Weight lines keep their rate a kg, With Tax and retail lines a gram; the head names the unit the rates are printed per.
  const style = lineStyle(record), per = rateUnits[style === 'full' ? unit : 'g'];
  const party = retail ? safeText([record.name, show.has('partyBusiness') ? record.businessName : '', show.has('partyPhone') ? (record.phones ?? []).join(', ') : '', show.has('partyAddress') ? record.city : ''].filter(Boolean).join('\n'))
    : partyLines(customer, record.customerName, show);
  const copies = settings.copies?.length ? settings.copies : ['Original'];
  const document = await render(company, 'DELIVERY SLIP', record.code, `Delivered ${date(record.date)}`, demo, fonts, copies, ({ doc, table, top, left, f, gap, w, sign }) => {
    let y = table({ startY: top, head: [[record.type === 'purchase_return' ? 'RETURNED TO' : 'DELIVER TO', 'SLIP DETAILS']],
      body: [[party, [`${retail ? 'Retail bill' : 'Invoice'}: ${record.code}`, `Date: ${date(record.date)}`, record.metal ? `Metal: ${record.metal}` : '', `Items: ${countFormat.format(lines.length)}`].filter(Boolean).join('\n')]],
      columnStyles: { 0: { cellWidth: w(100) }, 1: { cellWidth: w(76) } } });
    type Column = [head: string, width: number, cell: (l: ERPRecord['lines'][number]) => string, total?: string];
    const sum = (pick: (l: ERPRecord['lines'][number]) => number) => lines.reduce((t, l) => t + (pick(l) || 0), 0);
    const columns: Column[] = [
      ['#', 8, l => String(lines.indexOf(l) + 1), ''],
      ['Item', 40, l => safeText(`${l.label || l.description || 'Item'}${l.label && l.description ? ` (${l.description})` : ''}${show.has('hsn') && l.hsn ? `\nHSN ${l.hsn}` : ''}${sampleRow(l)}`), 'Total'],
      ...(noWeight ? [] : [[`Weight (${unit})`, 22, l => imitation && !l.weightMg ? '-' : wu(l.weightMg), wu(sum(l => l.weightMg))] as Column]),
      ...(show.has('bags') && !imitation ? [[`Bags (no. x ${unit})`, 22, l => bagRows(l, unit), String(sum(l => l.bagCount) || '-')] as Column] : []),
      ...(noWeight || imitation ? [] : [[`Net (${unit})`, 22, l => wu(l.netWeightMg || l.weightMg), wu(sum(l => l.netWeightMg || l.weightMg))] as Column]),
      ...(counted ? [['Pieces', 16, l => l.pieces ? countFormat.format(l.pieces) : '-', sum(l => l.pieces) ? countFormat.format(sum(l => l.pieces)) : '-'] as Column] : []),
      ...(touch ? [['Purity', 18, l => l.touchBps ? pct(l.touchBps) : '-', '']] as Column[] : []),
      // Retail and With Tax lines are in rupees and carry no fine, so the column shows only when a line has some.
      ...(touch && lines.some(l => l.fineMg) ? [[`Fine (${unit})`, 20, l => wu(l.fineMg), wu(sum(l => l.fineMg))]] as Column[] : []),
      ...(rates ? [[noWeight ? 'Rate (INR)' : `Rate (INR / ${per})`, per === 'kg' ? 26 : 22, l => l.rateType === 'retail' ? (l.retailUnit === 'fixed' ? `${l.pieces} x ${rateAmount(l.ratePaise, l.rateMilli)}` : retailGram(l)) : l.rateType === 'piece' ? `${l.pieces} pc x ${rateAmount(l.ratePaise, l.rateMilli)}` : style === 'full' ? unitRateText(l.ratePaise, per) : !l.netWeightMg && l.pieces ? `${rateAmount(l.ratePaise, l.rateMilli)}${noWeight ? '' : ' / pc'}` : gramRate(l.ratePaise, l.rateMilli), ''], ['Amount (INR)', 26, l => amount(l.amountPaise), amount(sum(l => l.amountPaise))]] as Column[] : []),
    ];
    // The item takes what the figures leave, at least 34 mm of A4: with many columns chosen, the figures narrow to make room.
    const figures = columns.reduce((t, c, i) => i === 1 ? t : t + c[1], 0), room = 176 - 34;
    // With money among so many, the print is smaller too: a rate or an amount broken over two lines reads as another figure.
    const tight = figures > room && rates;
    if (figures > room) for (const [i, c] of columns.entries()) if (i !== 1) c[1] = c[1] * room / figures;
    columns[1][1] = 176 - columns.reduce((t, c, i) => i === 1 ? t : t + c[1], 0);
    const body = lines.map(l => columns.map(c => c[2](l)));
    y = table({ startY: y + gap(9), head: [columns.map(c => c[0])], body: [...body, columns.map(c => c[3] ?? '')],
      styles: { fontSize: f(tight ? 7.4 : 8.5), cellPadding: { top: gap(3), right: 1.8, bottom: gap(3), left: 1.8 } },
      columnStyles: Object.fromEntries(columns.map((c, i) => [i, { cellWidth: w(c[1]), halign: i > 1 ? 'right' : 'left' }])),
      didParseCell: ({ section, column, row, cell }) => { if (section === 'head' && column.index > 1) cell.styles.halign = 'right'; if (section === 'body' && row.index === body.length) { cell.styles.fontStyle = 'bold'; cell.styles.fillColor = 245; } } });
    if (rates) {
      const totals = [...(record.discountPaise ? [['Discount', `- ${amount(record.discountPaise)}`]] : []), ...(record.noTax ? [] : gstRows(lines, record.igst).map(x => [x.label, amount(x.paise)])), ['Total (INR)', amount(record.amountPaise)]];
      y = table({ startY: y + gap(5), body: totals, tableWidth: w(86), margin: { left: left + w(90) }, pageBreak: 'avoid',
        columnStyles: { 0: { cellWidth: w(44) }, 1: { cellWidth: w(42), halign: 'right' } },
        didParseCell: ({ row, cell }) => { if (String(row.raw && (row.raw as string[])[0]) === 'Total (INR)') { cell.styles.fontStyle = 'bold'; cell.styles.fillColor = 245; } } });
    }
    if (show.has('notes') && record.notes) y = table({ startY: y + gap(8), head: [['NOTES']], body: [[safeText(record.notes)]], tableWidth: w(176) });
    // The receiver signs at the left for the goods; the business signs at the right.
    if (show.has('slipReceiver')) {
      const at = y;
      table({ startY: at + gap(8), pageBreak: 'avoid', tableWidth: w(70), margin: { left },
        body: [['Received the above goods in good condition'], [''], ["Receiver's name and signature"]],
        styles: { halign: 'center', fontSize: f(8.5), cellPadding: 1.5, lineWidth: 0 },
        didParseCell: ({ row, cell }) => { if (row.index === 1) cell.styles.minCellHeight = gap(15); if (row.index === 2) { cell.styles.lineWidth = { top: .3 }; cell.styles.lineColor = 60; } if (row.index === 0) cell.styles.fontStyle = 'bold'; } });
      sign(at);
    } else sign(y);
  });
  return { document, filename: fileName(`Delivery-slip-${record.code}`) };
}

export async function exportDeliverySlipPDF(record: ERPRecord, company: Company, records: ERPRecord[]) {
  const result = await buildDeliverySlipPDF(record, forPDF(company), records);
  savePDF(result.document, result.filename);
}

/** Print: the delivery slip in this browser's print dialog. */
export async function printDeliverySlip(record: ERPRecord, company: Company, records: ERPRecord[]) {
  await printDocument(() => buildDeliverySlipPDF(record, company, records));
}

/** Instant Print: the delivery slip on the computer and printer its page names (else the document's route), as many times as it says. */
export async function instantDeliverySlip(record: ERPRecord, company: Company, records: ERPRecord[]): Promise<string> {
  const page = forPage(company, 'delivery');
  return instantPrint(page, record, () => buildDeliverySlipPDF(record, page, records), `Delivery slip ${record.code}`, undefined,
    () => import('./layoutvars').then(m => m.documentVars(record, page)));
}

// The cost estimate's colours, the same as on screen: cost red, cash price blue, debit price violet, profit green, GST amber.
const tone = { cost: [190, 18, 60], cash: [29, 78, 216], debit: [109, 40, 217], profit: [21, 128, 61], gst: [180, 83, 9], metal: [146, 64, 14] } satisfies Record<string, Color>;
type CellStyles = NonNullable<UserOptions['styles']>;

/** A product's cost estimates (the marginer): one version, or every version after a table setting them side by side, each
 * version then on its own page. A version shows its answer, its cost group by group (each line's quantity, rate and amount),
 * then the cash and debit price worked out step by step. What is on screen prints, saved or not. */
async function drawMarginerPDFPages(product: ERPRecord, versions: Marginer[], company: Company, fonts?: PDFFonts) {
  if (!versions.length) throw new Error('There is no cost estimate to export yet.');
  company = reportSheet(company);
  const today = businessToday(), all = versions.length > 1;
  const reference = [product.name, product.code].filter(Boolean).join(' - ');
  const document = await render(company, all ? 'COST ESTIMATES' : 'COST ESTIMATE', reference, `As on ${date(today)}`, false, fonts, [''], ({ table, top, f, gap, w }) => {
    const cell = (content: string, color?: Color, bold = false, extra: CellStyles & { colSpan?: number } = {}): CellInput => {
      const { colSpan, ...styles } = extra;
      return { content: safeText(content), colSpan, styles: { ...(color === undefined ? {} : { textColor: color }), ...(bold ? { fontStyle: 'bold' as const } : {}), ...styles } };
    };
    const right = (content: string) => cell(content, undefined, false, { halign: 'right' });
    const title = (content: string, colSpan: number) => cell(content, 20, true, { colSpan, fontSize: f(12), fillColor: false, lineWidth: 0 });
    const pad = (v: number) => ({ top: gap(v), bottom: gap(v), left: w(2.5), right: w(2.5) });
    let y = top;
    if (all) {
      const ts = versions.map(marginTotals);
      const rows: [string, (t: ReturnType<typeof marginTotals>, m: Marginer) => string, Color?, boolean?][] = [
        ['Cost lines', t => amount(t.linesPaise)], ['Material cost', (_, m) => amount(m.materialPaise)], ['Other cost', (_, m) => amount(m.otherPaise)],
        ['Total cost', t => amount(t.costPaise), tone.cost, true],
        ['Cash margin (profit)', (t, m) => `${pct(m.cashMarginBps)}  ·  ${amount(t.cashProfit)}`, tone.profit],
        ['Cash price without GST', t => amount(t.cashBeforeGst)], ['Cash price with GST', t => amount(t.cashPrice), tone.cash, true],
        ['Cost on credit', t => amount(t.creditCostPaise)], ['Debit margin (profit)', (t, m) => `${pct(m.debitMarginBps)}  ·  ${amount(t.debitProfit)}`, tone.profit],
        ['Debit price without GST', t => amount(t.debitBeforeGst)], ['Debit price with GST', t => amount(t.debitPrice), tone.debit, true],
        ['GST', (_, m) => pct(m.gstBps), tone.gst], ['Metal (g)', t => t.mg ? weight(t.mg) : '-', tone.metal], ['Days', t => String(t.days)],
        ['Cash per piece with GST', t => t.pieceCash ? amount(t.pieceCash) : '-'],
      ];
      const col = w(120) / versions.length;
      y = table({ startY: y, head: [[title('All versions side by side', versions.length + 1)], ['', ...versions.map(m => right(`${m.name}${m.primary ? ' (primary)' : ''}`))]],
        body: rows.map(([label, show, color, bold]) => [cell(label, undefined, bold), ...versions.map((m, i) => cell(show(ts[i], m), color, bold, { halign: 'right' }))]),
        columnStyles: Object.fromEntries([[0, { cellWidth: w(56) }], ...versions.map((_, i) => [i + 1, { cellWidth: col }])]),
        styles: { fontSize: f(versions.length > 4 ? 7.6 : 8.6), cellPadding: pad(1.7) } });
    }
    for (const m of versions) {
      const t = marginTotals(m);
      // The answer first: what the product costs and what it sells for.
      y = table({ startY: y, pageBreak: all ? 'always' : 'auto',
        head: [[title(`${m.name}${m.primary ? '  ·  primary' : ''}`, 4)], ['Total cost (INR)', 'Cash price with GST (INR)', 'Debit price with GST (INR)', 'Cash profit (INR)']],
        body: [[cell(amount(t.costPaise), tone.cost, true), cell(amount(t.cashPrice), tone.cash, true), cell(amount(t.debitPrice), tone.debit, true), cell(amount(t.cashProfit), tone.profit, true)]],
        styles: { fontSize: f(11), cellPadding: pad(2.2), fillColor: 249 }, columnStyles: { 0: { cellWidth: w(44) }, 1: { cellWidth: w(44) }, 2: { cellWidth: w(44) }, 3: { cellWidth: w(44) } } });
      // Group by group: the group and its total, then its lines.
      const lines: CellInput[][] = (m?.groups ?? []).flatMap((g, gi) => {
        const gt = t?.groups?.[gi] ?? { paise: 0, creditPaise: 0 };
        const head = [cell(`${g.name || 'Group'}  (${(g.lines ?? []).length ? `${(g.lines ?? []).length} ${(g.lines ?? []).length === 1 ? 'line' : 'lines'}` : 'no costs'})`, 20, true, { colSpan: 5, fillColor: 244 }),
          cell(gt.creditPaise !== gt.paise ? `${amount(gt.paise)}\ncredit ${amount(gt.creditPaise)}` : amount(gt.paise), 20, true, { fillColor: 244, halign: 'right' })];
        if (!(g.lines ?? []).length) return [head];
        return [head, ...(g.lines ?? []).map(l => {
          const cost = marginLineCost(l), credit = marginLineCost(l, true), unit = marginRateUnit(l);
          return [cell(l.name || '-'), cell(marginQtyText(l)), right(`${rateAmount(l.ratePaise, l.rateMilli)} / ${unit}`), right(l.creditPaise || l.creditMilli ? `${rateAmount(l.creditPaise, l.creditMilli)} / ${unit}` : 'Same'), right(l.days ? String(l.days) : '-'),
            right(credit !== cost ? `${amount(cost)}\ncredit ${amount(credit)}` : amount(cost))];
        })];
      });
      const sum = (label: string, value: string, color?: Color, bold = false) => [cell(label, color, bold, { colSpan: 5, halign: 'right' }), cell(value, color, bold, { halign: 'right' })];
      y = table({ startY: y + gap(6), head: [['Cost by group', 'Quantity', right('Rate (INR)'), right('Credit rate (INR)'), right('Days'), right('Amount (INR)')]],
        body: [...lines, sum('Cost lines', amount(t.linesPaise)), sum('Material cost', amount(m.materialPaise)), sum('Other cost', amount(m.otherPaise)), sum('Total cost', amount(t.costPaise), tone.cost, true),
          ...(t.creditCostPaise !== t.costPaise ? [sum('Total cost on credit (the debit price starts here)', amount(t.creditCostPaise), tone.cost)] : [])],
        columnStyles: { 0: { cellWidth: w(50) }, 1: { cellWidth: w(32) }, 2: { cellWidth: w(26) }, 3: { cellWidth: w(26) }, 4: { cellWidth: w(12) }, 5: { cellWidth: w(30) } },
        styles: { fontSize: f(8.4), cellPadding: pad(1.5) } });
      // The price, step by step: cost, plus the margin (the profit), plus GST.
      const row = (label: string, cash: string, debit: string, o: { color?: Color; cash?: Color; debit?: Color; bold?: boolean; size?: number } = {}) => {
        const extra: CellStyles = { halign: 'right', ...(o.size ? { fontSize: f(o.size) } : {}) };
        return [cell(label, o.color, o.bold), cell(cash, o.cash ?? o.color, o.bold, extra), cell(debit, o.debit ?? o.color, o.bold, extra)];
      };
      const perPiece = (paise: number) => amount(Math.round(paise / m.piecesPerKg));
      y = table({ startY: y + gap(6), pageBreak: 'avoid', head: [['Price worked out', right('Cash (INR)'), right('Debit (INR)')]],
        body: [row('Cost', amount(t.costPaise), amount(t.creditCostPaise), { color: tone.cost }),
          row('+ Margin (your profit)', `${pct(m.cashMarginBps)}  ·  ${amount(t.cashProfit)}`, `${pct(m.debitMarginBps)}  ·  ${amount(t.debitProfit)}`, { color: tone.profit }),
          row('= Price without GST', amount(t.cashBeforeGst), amount(t.debitBeforeGst), { bold: true }),
          row(`+ GST ${pct(m.gstBps)}`, amount(t.cashGst), amount(t.debitGst), { color: tone.gst }),
          row('= Price with GST', amount(t.cashPrice), amount(t.debitPrice), { bold: true, cash: tone.cash, debit: tone.debit, size: 10.5 }),
          ...(m.piecesPerKg > 0 ? [row(`Per piece cost (${m.piecesPerKg} pieces per kg)`, perPiece(t.costPaise), perPiece(t.creditCostPaise)),
            row('Per piece without GST', amount(t.pieceCashBeforeGst), amount(t.pieceDebitBeforeGst)),
            row('Per piece with GST', amount(t.pieceCash), amount(t.pieceDebit), { bold: true, cash: tone.cash, debit: tone.debit })] : [])],
        columnStyles: { 0: { cellWidth: w(76) }, 1: { cellWidth: w(50) }, 2: { cellWidth: w(50) } }, styles: { fontSize: f(9), cellPadding: pad(1.6) } });
      const facts = [t.mg ? `Metal ${weight(t.mg)} g` : '', t.days ? `${t.days} days of work` : '', t.debitUplift ? `Debit sells ${amount(t.debitUplift)} above cash (with GST)` : '', m.updatedAt ? `Saved ${date(m.updatedAt)}` : ''].filter(Boolean).join('   ·   ');
      y = table({ startY: y + gap(6), pageBreak: 'avoid', body: [...(facts ? [[cell(facts, tone.metal, true)]] : []), ...(m.notes.trim() ? [[cell(`Notes: ${m.notes.trim()}`, 60)]] : []),
        [cell('Cost = cost lines + material + other cost. The debit price starts from the credit rates (the cash rate where a line has none). Profit is the margin; GST is collected for the government and left out of it.', 110)]],
        styles: { fontSize: f(8.2), cellPadding: pad(1.2), lineWidth: 0 } });
    }
  });
  return { document, filename: fileName(`Cost-estimate-${product.code || product.name}-${all ? 'all-versions' : versions[0].name}`) };
}

export async function exportMarginerPDF(product: ERPRecord, versions: Marginer[], company: Company) {
  const result = await buildMarginerPDF(product, versions, forPDF(company));
  savePDF(result.document, result.filename);
}

// Each document as the rest of the app makes it: with the "Preparing PDF" panel over the page meanwhile (waiting.svelte.ts).
export const buildRecordPDF = preparing(drawRecordPDFPages);
export const buildProductLabelsPDF = preparing(drawProductLabelsPDFPages);
export const buildRackSheetsPDF = preparing(drawRackSheetsPDFPages);
export const buildCustomerStatementPDF = preparing(drawCustomerStatementPDFPages);
export const buildEmployeeStatementPDF = preparing(drawEmployeeStatementPDFPages);
export const buildSettlementPDF = preparing(drawSettlementPDFPages);
export const buildMetalStatementPDF = preparing(drawMetalStatementPDFPages);
export const buildLowStockPDF = preparing(drawLowStockPDFPages);
export const buildOrderSlipPDF = preparing(drawOrderSlipPDFPages);
export const buildDeliverySlipPDF = preparing(drawDeliverySlipPDFPages);
export const buildMarginerPDF = preparing(drawMarginerPDFPages);
