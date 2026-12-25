import { jsPDF } from 'jspdf';
import { cadLabelLines, cadLabelSize, cadLabelText, type CadLabelLook } from './cadlabels';
import { codeDefaults, drawQr } from './codes';
import { loadFonts, safeText, withFonts } from './pdf';
import { designCode, type StorageItem } from './storage';
import { preparing } from './waiting.svelte';
// The PDF of the stickers for the dies of CAD designs (cadlabels.ts says what is on one).

const line = 0.3528 * 1.18; // a point of type in mm, with the space between lines
function drawLabel(doc: jsPDF, item: StorageItem, x: number, y: number, w: number, h: number, look: CadLabelLook) {
 const code = designCode(item), pad = Math.min(1, w * 0.05);
 // The largest type, up to most, that keeps text within a width.
 const fit = (text: string, width: number, most: number) => { doc.setFontSize(10); return Math.min(most, 10 * width / Math.max(0.1, doc.getTextWidth(text))); };
 doc.setTextColor(0, 0, 0);
 if (h > w) {
  doc.setFont('Inter', 'bold');
  const size = fit(code, w - 2 * pad, 9), side = Math.min(w - 2 * pad, h - size * line - 2 * pad);
  drawQr(doc, cadLabelText(item, look.link), x + (w - side) / 2, y + pad, side, codeDefaults);
  doc.setFontSize(size); doc.text(code, x + w / 2, y + pad + side + size * line * 0.8, { align: 'center' });
  return;
 }
 const side = h - 2 * pad, left = x + pad + side + 1, width = x + w - pad - left;
 drawQr(doc, cadLabelText(item, look.link), x + pad, y + pad, side, codeDefaults);
 doc.setFont('Inter', 'bold');
 // The ID stands on two lines, its first letters above, so its digits are large enough to read by eye.
 const [head, digits] = [code.slice(0, 4), code.slice(4)], size = fit(digits, width, 11), small = Math.min(7.5, Math.max(4.2, h * 0.27));
 let at = y + pad + size * line * 0.55;
 doc.setFontSize(Math.min(size, small)); doc.text(head, left, at); at += size * line;
 doc.setFontSize(size); doc.text(digits, left, at); at += small * line * 1.15;
 doc.setFont('Inter', 'normal'); doc.setFontSize(small);
 const rows = cadLabelLines(item, look).flatMap(text => (doc.splitTextToSize(safeText(text), width) as string[]).slice(0, 2));
 for (const text of rows) { if (at > y + h - pad) break; doc.text(text, left, at); at += small * line; }
}

export const buildCadLabels = preparing(async (items: StorageItem[], look: CadLabelLook) => {
 const { w, h } = cadLabelSize(look.size), all = items.flatMap(i => Array.from({ length: Math.min(50, Math.max(1, Math.round(look.copies) || 1)) }, () => i));
 const format: [number, number] = look.sheet ? [210, 297] : [w, h], turn = (size: [number, number]) => size[0] > size[1] ? 'landscape' as const : 'portrait' as const;
 const doc = withFonts(new jsPDF({ unit: 'mm', format, orientation: turn(format), compress: true, putOnlyUsedFonts: true }), await loadFonts());
 // On a sheet the stickers stand 2 mm apart inside faint lines to cut along.
 const M = 8, gap = 2, cols = Math.floor((210 - 2 * M + gap) / (w + gap)), rows = Math.floor((297 - 2 * M + gap) / (h + gap)), each = look.sheet ? cols * rows : 1;
 all.forEach((item, i) => {
  if (i && i % each === 0) doc.addPage(format, turn(format));
  const at = i % each, x = look.sheet ? M + (at % cols) * (w + gap) : 0, y = look.sheet ? M + Math.floor(at / cols) * (h + gap) : 0;
  if (look.sheet) { doc.setDrawColor(215, 215, 215); doc.setLineWidth(0.1); doc.rect(x, y, w, h, 'S'); }
  drawLabel(doc, item, x, y, w, h, look);
 });
 return { document: doc, filename: items.length === 1 ? `${designCode(items[0])}-qr.pdf` : `design-qr-codes-${items.length}.pdf` };
});
