// Product labels drawn from a layout AnnexOne Desktop made (its Labels page; the API's PrintingLayout), in this browser: the
// preview in Generate barcodes, and its PDF and Print. Instant Print sends the layout to AnnexOne Desktop, which draws it the same
// way. A layout places elements in millimetres from its top left corner (backend desktop.rs LayoutElement): text with {{key}}
// variables, a field (label, value, suffix), a QR code, a barcode (CODE128 and the like, JsBarcode), a line, a box or an image.
import type { jsPDF } from 'jspdf';
import { barSvg, barsOf, drawBarcode, drawQr, qrSvg, companyLook } from './codes';
import type { CodeLook } from './types';

export interface LayoutElement { id: string; type: string; field?: string; label?: string; value?: string; suffix?: string; x: number; y: number; width: number; height: number; fontSize?: number; fontWeight?: string; align?: string; rotate?: number; stroke?: number; upper?: boolean; barcodeType?: string; showValue?: boolean;
 // A QR code's or barcode's own look over the company's (Desktop's designer sets them): error correction (ecc L/M/Q/H), colour,
 // clear edge in modules (quiet), a QR code's module shape (codeStyle square/rounded/dots) and the box's fill (its background).
 ecc?: string; color?: string; quiet?: number; codeStyle?: string; fill?: string }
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
const height = (l: LabelLayout) => l.heightMm || 25;
// A layout's sizes and places go into SVG markup as they are, and a layout is what somebody with the printing right sent: each
// is made a number first, so text in the place of a number cannot become markup in the page of whoever opens the label.
const num = (v: unknown, other = 0) => { const n = Number(v); return Number.isFinite(n) ? n : other; };
const tidy = (l: LabelLayout): LabelLayout => ({ ...l, widthMm: num(l.widthMm, 50), heightMm: num(l.heightMm), elements: (Array.isArray(l.elements) ? l.elements : []).map(e => ({ ...e, x: num(e.x), y: num(e.y), width: num(e.width), height: num(e.height), fontSize: num(e.fontSize), rotate: num(e.rotate), stroke: num(e.stroke) })) });
// An element's own code look, as AnnexOne Desktop draws it (its layout.js withLook), so the preview here is what it prints: what
// the designer set on the element wins, and the rest follows the company's look (Settings → Printing).
const lookOf = (e: LayoutElement): CodeLook => { const c = companyLook(); return { qrLevel: (e.ecc || c.qrLevel || 'M') as CodeLook['qrLevel'], dark: e.color || c.dark || '#000000', light: e.fill || c.light || '#ffffff', quiet: String(e.quiet ?? c.quiet ?? 0) as CodeLook['quiet'], qrStyle: (e.codeStyle || c.qrStyle || 'square') as CodeLook['qrStyle'], barWidth: 'normal' }; };
const showText = (e: LayoutElement) => e.showValue ?? companyLook().barText === 'show';
// An SVG drawing placed in the label's box, kept a vector.
const place = (svg: string, x: number, y: number, w: number, h: number, turn: string) => `<g${turn}>${svg.replace('<svg ', `<svg x="${x}" y="${y}" width="${w}" height="${h}" `)}</g>`;

// A picture is one inside the layout or a stored image. The layout is a colleague's, and this browser asks for its pictures as the
// person looking: any other address of the app would be opened in their name.
const picture = (src?: string) => !!src && /^(data:image\/|\/api\/images\/[A-Za-z0-9-]{1,64}(\?size=thumb)?$)/.test(src);
const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

/** The label drawn as SVG markup for the preview, 1 unit a millimetre. */
export async function layoutSvg(layout: LabelLayout, vars: LabelVars): Promise<string> {
 const l = tidy(layout);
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
   const side = Math.min(box.w, box.h);
   parts.push(place(qrSvg(t, lookOf(e)), box.x + (box.w - side) / 2, box.y + (box.h - side) / 2, side, side, turn));
  } else if (e.type === 'barcode') {
   const b = await barsOf(codeText(e, vars), e.barcodeType || companyLook().barFormat, lookOf(e));
   if (b) parts.push(place(barSvg(b, lookOf(e), box, showText(e)), box.x, box.y, box.w, box.h, turn));
  } else if (e.type === 'line') {
   const s = e.stroke || 0.3;
   parts.push(box.w >= box.h ? `<line x1="${box.x}" y1="${box.y + box.h / 2}" x2="${box.x + box.w}" y2="${box.y + box.h / 2}" stroke="#000" stroke-width="${s}"/>` : `<line x1="${box.x + box.w / 2}" y1="${box.y}" x2="${box.x + box.w / 2}" y2="${box.y + box.h}" stroke="#000" stroke-width="${s}"/>`);
  } else if (e.type === 'box') parts.push(`<rect x="${box.x}" y="${box.y}" width="${box.w}" height="${box.h}" fill="none" stroke="#000" stroke-width="${e.stroke || 0.3}"/>`);
  else if (e.type === 'image') { const src = e.field ? vars[e.field] : e.value; if (src && picture(src)) parts.push(`<image href="${esc(src)}" x="${box.x}" y="${box.y}" width="${box.w}" height="${box.h}" preserveAspectRatio="xMidYMid meet"/>`); }
 }
 return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="100%" height="100%">${parts.join('')}</svg>`;
}

/** Labels drawn from a layout into a PDF, one label a page at the layout's size, each as many times as its copies. */
export async function layoutLabelsPDF(layout: LabelLayout, labels: { vars: LabelVars; copies: number }[]): Promise<{ document: jsPDF; filename: string }> {
 const { jsPDF } = await import('jspdf');
 const l = tidy(layout);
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
     const side = Math.min(box.w, box.h);
     drawQr(doc, t, box.x + (box.w - side) / 2, box.y + (box.h - side) / 2, side, lookOf(e));
    } else if (e.type === 'barcode') {
     const b = await barsOf(codeText(e, vars), e.barcodeType || companyLook().barFormat, lookOf(e));
     if (b) drawBarcode(doc, b, box.x, box.y, box.w, box.h, lookOf(e), showText(e));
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
