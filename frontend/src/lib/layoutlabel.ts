// Product labels drawn from a layout AnnexOne Desktop made (its Labels page; the API's PrintingLayout), in this browser: the
// preview in Generate barcodes, and its PDF and Print. Instant Print sends the layout to AnnexOne Desktop, which draws it the same
// way. A layout places elements in millimetres from its top left corner (backend printing.go LayoutElement): text with {{key}}
// variables, a field (label, value, suffix), a QR code, a barcode (CODE128 and the like, JsBarcode), a line, a box or an image.
import QRCode from 'qrcode';
import type { jsPDF } from 'jspdf';

export interface LayoutElement { id: string; type: string; field?: string; label?: string; value?: string; suffix?: string; x: number; y: number; width: number; height: number; fontSize?: number; fontWeight?: string; align?: string; rotate?: number; stroke?: number; upper?: boolean; barcodeType?: string; showValue?: boolean }
export interface LabelLayout { id: string; name: string; type: string; paper: string; widthMm: number; heightMm: number; margins?: { top: number; right: number; bottom: number; left: number }; isDefault?: boolean; preset?: boolean; hidden?: boolean; elements: LayoutElement[] }
export type LabelVars = Record<string, string>;

const fill = (text: string, vars: LabelVars) => text.replace(/\{\{\s*([A-Za-z0-9_]+)\s*\}\}/g, (_, k: string) => vars[k] ?? '');
/** What a text or field element prints; '' prints nothing (a field with no value leaves its label out too). */
export function elementText(e: LayoutElement, vars: LabelVars): string {
 let t = '';
 if (e.type === 'text') t = fill(e.value ?? '', vars);
 else if (e.type === 'field') { const v = vars[e.field ?? ''] ?? ''; t = v ? `${e.label ?? ''}${v}${e.suffix ?? ''}` : ''; }
 return e.upper ? t.toUpperCase() : t;
}
/** The text a QR code or barcode holds: its variable, or its value with {{key}}. */
export const codeText = (e: LayoutElement, vars: LabelVars) => e.field ? vars[e.field] ?? '' : fill(e.value ?? '', vars);
// Desktop's barcode types by JsBarcode's names; anything else is CODE128, which holds any text.
const barFormat = (t?: string) => { const k = (t ?? '').toUpperCase().replace(/[^A-Z0-9]/g, ''); return ['CODE128', 'CODE39', 'EAN13', 'EAN8', 'UPC', 'ITF14', 'MSI', 'CODABAR'].includes(k) ? k : 'CODE128'; };
const height = (l: LabelLayout) => l.heightMm || 25;

/** A barcode as an SVG drawing (its bars as rects), or '' when the text cannot be encoded in its type. */
export async function barcodeSvg(text: string, type?: string, showValue = false): Promise<string> {
 if (!text) return '';
 try {
  const { default: JsBarcode } = await import('jsbarcode');
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  JsBarcode(svg, text, { format: barFormat(type), displayValue: showValue, margin: 0, height: 60, fontSize: 14, textMargin: 1 });
  svg.setAttribute('preserveAspectRatio', 'none');
  return svg.outerHTML;
 } catch { return ''; }
}

async function barcodePng(text: string, type?: string, showValue = false): Promise<string> {
 try { const { default: JsBarcode } = await import('jsbarcode'); const canvas = document.createElement('canvas'); JsBarcode(canvas, text, { format: barFormat(type), displayValue: showValue, margin: 0, height: 80, width: 3, fontSize: 18 }); return canvas.toDataURL('image/png'); } catch { return ''; }
}

const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

/** The label drawn as SVG markup for the preview, 1 unit a millimetre. */
export async function layoutSvg(l: LabelLayout, vars: LabelVars): Promise<string> {
 const w = l.widthMm, h = height(l);
 const parts: string[] = [`<rect x="0" y="0" width="${w}" height="${h}" fill="#fff"/>`];
 for (const e of l.elements) {
  const box = { x: e.x, y: e.y, w: Math.max(0.1, e.width), h: Math.max(0.1, e.height) };
  const turn = e.rotate ? ` transform="rotate(${e.rotate} ${box.x + box.w / 2} ${box.y + box.h / 2})"` : '';
  if (e.type === 'text' || e.type === 'field') {
   const t = elementText(e, vars); if (!t) continue;
   const size = (e.fontSize || 8) * 0.3528, anchor = e.align === 'center' ? 'middle' : e.align === 'right' ? 'end' : 'start';
   const tx = e.align === 'center' ? box.x + box.w / 2 : e.align === 'right' ? box.x + box.w : box.x;
   parts.push(`<text x="${tx}" y="${box.y + box.h / 2}" font-size="${size}" font-family="Helvetica, Arial, sans-serif" font-weight="${e.fontWeight === 'bold' ? 700 : 400}" text-anchor="${anchor}" dominant-baseline="central"${turn}>${esc(t)}</text>`);
  } else if (e.type === 'qrcode') {
   const t = codeText(e, vars); if (!t) continue;
   const side = Math.min(box.w, box.h), src = await QRCode.toDataURL(t, { margin: 0, width: 240 }).catch(() => '');
   if (src) parts.push(`<image href="${src}" x="${box.x + (box.w - side) / 2}" y="${box.y + (box.h - side) / 2}" width="${side}" height="${side}" style="image-rendering:pixelated"${turn}/>`);
  } else if (e.type === 'barcode') {
   const t = codeText(e, vars), svg = await barcodeSvg(t, e.barcodeType, e.showValue);
   if (svg) parts.push(`<svg x="${box.x}" y="${box.y}" width="${box.w}" height="${box.h}" viewBox="${/viewBox="([^"]+)"/.exec(svg)?.[1] ?? '0 0 100 60'}" preserveAspectRatio="none">${svg.replace(/^<svg[^>]*>|<\/svg>$/g, '')}</svg>`);
  } else if (e.type === 'line') {
   const s = e.stroke || 0.3;
   parts.push(box.w >= box.h ? `<line x1="${box.x}" y1="${box.y + box.h / 2}" x2="${box.x + box.w}" y2="${box.y + box.h / 2}" stroke="#000" stroke-width="${s}"/>` : `<line x1="${box.x + box.w / 2}" y1="${box.y}" x2="${box.x + box.w / 2}" y2="${box.y + box.h}" stroke="#000" stroke-width="${s}"/>`);
  } else if (e.type === 'box') parts.push(`<rect x="${box.x}" y="${box.y}" width="${box.w}" height="${box.h}" fill="none" stroke="#000" stroke-width="${e.stroke || 0.3}"/>`);
  else if (e.type === 'image') { const src = e.field ? vars[e.field] : e.value; if (src && /^(data:image\/|\/api\/)/.test(src)) parts.push(`<image href="${esc(src)}" x="${box.x}" y="${box.y}" width="${box.w}" height="${box.h}" preserveAspectRatio="xMidYMid meet"/>`); }
 }
 return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="100%" height="100%">${parts.join('')}</svg>`;
}

/** Labels drawn from a layout into a PDF, one label a page at the layout's size, each as many times as its copies. */
export async function layoutLabelsPDF(l: LabelLayout, labels: { vars: LabelVars; copies: number }[]): Promise<{ document: jsPDF; filename: string }> {
 const { jsPDF } = await import('jspdf');
 const w = l.widthMm, h = height(l);
 const doc = new jsPDF({ unit: 'mm', format: [w, h], orientation: w >= h ? 'landscape' : 'portrait' });
 let first = true;
 for (const { vars, copies } of labels) {
  for (let n = 0; n < Math.max(1, copies); n++) {
   if (!first) doc.addPage([w, h], w >= h ? 'landscape' : 'portrait');
   first = false;
   for (const e of l.elements) {
    const box = { x: e.x, y: e.y, w: Math.max(0.1, e.width), h: Math.max(0.1, e.height) };
    if (e.type === 'text' || e.type === 'field') {
     const t = elementText(e, vars); if (!t) continue;
     doc.setFont('helvetica', e.fontWeight === 'bold' ? 'bold' : 'normal'); doc.setFontSize(e.fontSize || 8);
     const align = (e.align === 'center' || e.align === 'right' ? e.align : 'left') as 'left' | 'center' | 'right';
     const turned = e.rotate === 90 || e.rotate === 270;
     if (turned) doc.text(t, box.x + box.w / 2, box.y + (e.rotate === 270 ? 0 : box.h), { angle: e.rotate === 270 ? 270 : 90, baseline: 'middle' });
     else doc.text(doc.splitTextToSize(t, box.w)[0] ?? t, align === 'center' ? box.x + box.w / 2 : align === 'right' ? box.x + box.w : box.x, box.y + box.h / 2, { align, baseline: 'middle' });
    } else if (e.type === 'qrcode') {
     const t = codeText(e, vars); if (!t) continue;
     const side = Math.min(box.w, box.h), src = await QRCode.toDataURL(t, { margin: 0, width: 300 }).catch(() => '');
     if (src) doc.addImage(src, 'PNG', box.x + (box.w - side) / 2, box.y + (box.h - side) / 2, side, side);
    } else if (e.type === 'barcode') {
     const src = await barcodePng(codeText(e, vars), e.barcodeType, e.showValue);
     if (src) doc.addImage(src, 'PNG', box.x, box.y, box.w, box.h);
    } else if (e.type === 'line') {
     doc.setLineWidth(e.stroke || 0.3);
     if (box.w >= box.h) doc.line(box.x, box.y + box.h / 2, box.x + box.w, box.y + box.h / 2); else doc.line(box.x + box.w / 2, box.y, box.x + box.w / 2, box.y + box.h);
    } else if (e.type === 'box') { doc.setLineWidth(e.stroke || 0.3); doc.rect(box.x, box.y, box.w, box.h); }
    else if (e.type === 'image') { const src = e.field ? vars[e.field] : e.value; if (src?.startsWith('data:image/')) { try { doc.addImage(src, box.x, box.y, box.w, box.h); } catch { /* not a picture jsPDF reads */ } } }
   }
  }
 }
 return { document: doc, filename: `Labels ${l.name}.pdf` };
}
