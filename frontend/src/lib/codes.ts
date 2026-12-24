// Every barcode and QR code the app prints or shows, in the company's look (Settings → Printing → Barcodes and QR codes; the
// API's CodeLook). They are drawn as shapes, never as pictures: a PDF, a browser print and a label printer get sharp edges at
// any size, where a small picture blurs and a QR code stops scanning. A label layout made in AnnexOne Desktop draws its codes
// with each element's own type, colour, edge, error correction and shape, and the company's where it sets none, as Desktop prints
// them (layoutlabel.ts lookOf).
import QRCode from 'qrcode';
import type { jsPDF } from 'jspdf';
import type { CodeLook } from './types';

export type Look = Required<CodeLook>;
export const codeDefaults: Look = { barFormat: 'CODE128', barText: 'show', barHeight: 'normal', barWidth: 'normal', qrLevel: 'M', qrStyle: 'square', qrText: 'hide', quiet: '1', dark: '#000000', light: '#ffffff' };
// A code's colours go into SVG markup as they are, and a layout's come from whoever made it: only what can be a colour does
// (#rrggbb, a name, rgb(…)), never quotes or brackets that would end the attribute they stand in.
export const safeColor = (c: unknown, other: string) => typeof c === 'string' && /^[#\w(),.% -]{1,40}$/.test(c) ? c : other;
const safe = (l: Look): Look => ({ ...l, dark: safeColor(l.dark, codeDefaults.dark), light: safeColor(l.light, codeDefaults.light) });
let look: Look = codeDefaults;
// The workspace sets the company's look each time the company loads or changes (setCompany); Settings' preview passes its draft.
// pdf: the look of PDFs that have their own (Settings → Printing → PDF files), for labels saved as a PDF.
export function setCodeLook(l?: CodeLook, pdf?: CodeLook) { look = safe({ ...codeDefaults, ...l }); chosen = l ?? {}; pdfLook = pdf; }
let pdfLook: CodeLook | undefined;
// What the company chose itself, without the defaults: a Desktop layout's codes follow it where they set nothing of their own.
let chosen: CodeLook = {};
export const companyLook = () => chosen;
export const pdfCodeLook = () => pdfLook;
export const codeLook = (over?: CodeLook): Look => over ? safe({ ...look, ...Object.fromEntries(Object.entries(over).filter(([, v]) => v !== undefined && v !== '')) }) : look;

// A QR code's dark modules as runs along each row ([column, row, length], in modules, the quiet edge included) and its side.
function qrRuns(text: string, l: Look) {
 const { modules } = QRCode.create(text, { errorCorrectionLevel: l.qrLevel });
 const n = modules.size, q = +l.quiet, runs: [number, number, number][] = [];
 for (let y = 0; y < n; y++) for (let x = 0, s = -1; x <= n; x++) {
  const d = x < n && !!modules.get(y, x);
  if (d && s < 0) s = x; else if (!d && s >= 0) { runs.push([s + q, y + q, x - s]); s = -1; }
 }
 return { size: n + 2 * q, runs };
}

/** A QR code as SVG markup, 1 unit a module; caption (when the look shows the QR code's text) goes under it. */
export function qrSvg(text: string, over?: CodeLook, caption = ''): string {
 const l = codeLook(over), { size, runs } = qrRuns(text, l), fs = size * 0.08, h = caption && l.qrText === 'show' ? size + fs * 1.6 : size;
 // Squares join into one bar a run; rounded bars get round ends; dots stay apart, one a module.
 const shapes = runs.map(([x, y, w]) => l.qrStyle === 'dots' ? Array.from({ length: w }, (_, i) => `<circle cx="${x + i + 0.5}" cy="${y + 0.5}" r="0.46"/>`).join('')
  : `<rect x="${x}" y="${y}" width="${w}" height="1"${l.qrStyle === 'rounded' ? ' rx="0.46"' : ''}/>`).join('');
 const text_ = h > size ? `<text x="${size / 2}" y="${size + fs * 1.15}" font-size="${fs}" font-family="Helvetica, Arial, sans-serif" text-anchor="middle" fill="${l.dark}">${esc(caption)}</text>` : '';
 return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${size} ${h}" shape-rendering="${l.qrStyle === 'square' ? 'crispEdges' : 'auto'}"><rect width="${size}" height="${h}" fill="${l.light}"/><g fill="${l.dark}">${shapes}</g>${text_}</svg>`;
}
/** A QR code for an <img>: the SVG as a data URL, sharp on screen and in a print at any zoom. */
export const qrUrl = (text: string, over?: CodeLook) => text ? `data:image/svg+xml;charset=utf-8,${encodeURIComponent(qrSvg(text, over))}` : '';

/** A QR code drawn into a PDF at (x, y), side wide, in the document's units. */
export function drawQr(doc: jsPDF, text: string, x: number, y: number, side: number, over?: CodeLook) {
 const l = codeLook(over), { size, runs } = qrRuns(text, l), c = side / size;
 doc.setFillColor(l.light); doc.rect(x, y, side, side, 'F'); doc.setFillColor(l.dark);
 for (const [mx, my, w] of runs) {
  if (l.qrStyle === 'dots') for (let i = 0; i < w; i++) doc.circle(x + (mx + i + 0.5) * c, y + (my + 0.5) * c, c * 0.46, 'F');
  else if (l.qrStyle === 'rounded') doc.roundedRect(x + mx * c, y + my * c, w * c, c, c * 0.46, c * 0.46, 'F');
  // A hair taller than a module, so rows meet without a seam in viewers that smooth edges.
  else doc.rect(x + mx * c, y + my * c, w * c, c + 0.02, 'F');
 }
 doc.setFillColor(255, 255, 255);
}

/** A barcode's encoded bars ('1' a dark module) and the text it prints under them. */
export interface Bars { bits: string; text: string }
// JsBarcode's names; a type the text cannot be written in (EAN13 takes 12 or 13 digits) falls back to CODE128, which holds any text.
const formats = ['CODE128', 'CODE39', 'EAN13', 'EAN8', 'UPC', 'ITF14', 'MSI', 'codabar'];
const formatOf = (t?: string) => formats.find(f => f.toUpperCase() === (t ?? '').toUpperCase().replace(/[^A-Z0-9]/g, '')) ?? '';
export async function barsOf(text: string, type?: string, over?: CodeLook): Promise<Bars | null> {
 if (!text) return null;
 const { default: JsBarcode } = await import('jsbarcode');
 for (const format of [...new Set([formatOf(type) || formatOf(codeLook(over).barFormat) || 'CODE128', 'CODE128'])]) {
  try { const o: { encodings?: { data: string }[] } = {}; JsBarcode(o, text, { format }); if (o.encodings?.length) return { bits: o.encodings.map(e => e.data).join(''), text }; } catch { /* not this type */ }
 }
 return null;
}

// The clear edge of a barcode is the look's quiet × 5 modules (a scanner wants about 10 on each side); a QR code's is quiet modules.
// Bar width thins or thickens each bar by part of a module: thin suits thermal printers, whose dots spread; bold, faint inks.
function barLayout(b: Bars, w: number, h: number, text: boolean, l: Look) {
 const q = +l.quiet * 5, m = w / (b.bits.length + 2 * q), fs = text ? Math.min(h * 0.26, m * 10) : 0, bh = h - fs * 1.2, ink = { thin: -0.15, normal: 0, bold: 0.12 }[l.barWidth] * m;
 const bars: [number, number][] = [];
 for (let i = 0, s = -1; i <= b.bits.length; i++) {
  const d = b.bits[i] === '1';
  if (d && s < 0) s = i; else if (!d && s >= 0) { bars.push([(q + s) * m - ink / 2, (i - s) * m + ink]); s = -1; }
 }
 return { bars, bh, fs };
}
/** A barcode's own size in pixels when nothing sets one (downloads, browser labels): module 2–4 px by bar width, height by bar height. */
export function barSize(b: Bars, over?: CodeLook) {
 const l = codeLook(over), m = { thin: 2, normal: 3, bold: 4 }[l.barWidth], w = (b.bits.length + 10 * +l.quiet) * m;
 return { w, h: Math.round(w * { short: 0.2, normal: 0.3, tall: 0.45 }[l.barHeight] + (l.barText === 'show' ? m * 12 : 0)) };
}
/** A barcode as SVG markup in a w × h box (its own size when not given); text: print its text under the bars. */
export function barSvg(b: Bars, over?: CodeLook, box?: { w: number; h: number }, text?: boolean): string {
 const l = codeLook(over), { w, h } = box ?? barSize(b, over), g = barLayout(b, w, h, text ?? l.barText === 'show', l);
 const t = g.fs ? `<text x="${w / 2}" y="${h - g.fs * 0.15}" font-size="${g.fs}" font-family="Helvetica, Arial, sans-serif" text-anchor="middle" fill="${l.dark}">${esc(b.text)}</text>` : '';
 return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" preserveAspectRatio="none" shape-rendering="crispEdges"><rect width="${w}" height="${h}" fill="${l.light}"/><g fill="${l.dark}">${g.bars.map(([x, bw]) => `<rect x="${x}" y="0" width="${bw}" height="${g.bh}"/>`).join('')}</g>${t}</svg>`;
}
/** A barcode drawn into a PDF in the box (x, y, w, h), in the document's units. */
export function drawBarcode(doc: jsPDF, b: Bars, x: number, y: number, w: number, h: number, over?: CodeLook, text?: boolean) {
 const l = codeLook(over), g = barLayout(b, w, h, text ?? l.barText === 'show', l);
 doc.setFillColor(l.light); doc.rect(x, y, w, h, 'F'); doc.setFillColor(l.dark);
 for (const [bx, bw] of g.bars) doc.rect(x + bx, y, bw, g.bh, 'F');
 if (g.fs) { doc.setFont('helvetica', 'normal'); doc.setFontSize(g.fs * doc.internal.scaleFactor); doc.setTextColor(l.dark); doc.text(b.text, x + w / 2, y + h, { align: 'center', baseline: 'bottom' }); doc.setTextColor(0, 0, 0); }
 doc.setFillColor(255, 255, 255);
}

/** SVG markup drawn into a PNG data URL w × h pixels: the downloads, made big enough to print. */
export async function svgPng(svg: string, w: number, h: number): Promise<string> {
 const img = new Image(); img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`; await img.decode();
 const canvas = Object.assign(document.createElement('canvas'), { width: Math.round(w), height: Math.round(h) });
 canvas.getContext('2d')!.drawImage(img, 0, 0, canvas.width, canvas.height);
 return canvas.toDataURL('image/png');
}
const esc = (s: string) => s.replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]!));
