import { barSize, barSvg, barsOf, qrSvg, svgPng } from './codes';
import { fullRackLabel, grams, percent, piecesOf, qtyLabel, stockTotal, type ERPRecord, type LabelSize } from './types';
import { labelCode } from './scan';
import { downloading, saveFile } from './waiting.svelte';
// Label size is kept per browser: each computer has its own label printer. Racks, products and pay slips each have their own size.
export type LabelUse = 'product' | 'rack' | 'slip';
export const labelPresets: { name: string; w: number; h: number }[] = [
 { name: '4 × 6 inch (101.6 × 152.4 mm)', w: 101.6, h: 152.4 }, { name: '50 × 25 mm', w: 50, h: 25 }, { name: '25 × 50 mm', w: 25, h: 50 }, { name: '60 × 40 mm (6 × 4 cm)', w: 60, h: 40 }, { name: '40 × 60 mm (4 × 6 cm)', w: 40, h: 60 },
 { name: '38 × 25 mm', w: 38, h: 25 }, { name: '50 × 30 mm', w: 50, h: 30 }, { name: '75 × 50 mm', w: 75, h: 50 }, { name: '100 × 50 mm', w: 100, h: 50 }, { name: '100 × 150 mm', w: 100, h: 150 },
];
// A clear edge that suits the paper, so the QR code scans and nothing is cut off; Settings can change it for a printer that feeds off-centre.
export const marginFor = (w: number, h: number) => Math.min(6, Math.max(2, Math.round(Math.min(w, h) * 0.08)));
const keys: Record<LabelUse, string> = { product: 'annexprime-label-size', rack: 'annexprime-rack-label-size', slip: 'annexprime-slip-label-size' };
export function getLabelSize(use: LabelUse = 'product'): LabelSize {
 try { const s = JSON.parse(localStorage.getItem(keys[use]) || 'null'); if (s && s.w >= 10 && s.h >= 10) return { m: marginFor(s.w, s.h), ...s }; } catch { /* no storage */ }
 // A pay slip lists works, so it starts on the big shipping label (4 × 6 inch) with a narrower edge.
 return use === 'rack' ? { w: 101.6, h: 152.4, m: 6 } : use === 'slip' ? { w: 101.6, h: 152.4, m: 4 } : { w: 50, h: 25, m: 2 };
}
export function setLabelSize(use: LabelUse, size: LabelSize) { try { localStorage.setItem(keys[use], JSON.stringify(size)); } catch { /* no storage */ } }
export interface Label { qr: string; title: string; lines: string[] }
// The QR value is the record's QR code, so the search box or a scanner opens it. Narrowed to one stock touch, the code carries
// the touch (*T, as Generate barcodes writes it: PRD-0007*T91.6), so a scan opens that touch alone and a bill takes it at once.
export const touchCode = (p: Pick<ERPRecord,'qrCode'|'code'>, touchBps?: number) => touchBps ? labelCode(p.qrCode || p.code, { touchBps }) : p.qrCode || p.code;
export const productLabel = (p: ERPRecord, touchBps?: number): Label => {
 if (touchBps) {
  const s = p.stocks.find(x => x.touchBps === touchBps);
  return { qr: touchCode(p, touchBps), title: p.name, lines: [p.qrCode || p.code, `${percent(touchBps)} · ${qtyLabel(s?.weightMg ?? 0, s?.pieces ?? 0)}`] };
 }
 return { qr: p.qrCode || p.code, title: p.name, lines: [p.qrCode || p.code, `${p.metal} · ${qtyLabel(stockTotal(p), piecesOf(p.stocks))}`] };
};

// Barcodes print as SVG (bars as shapes) in the company's look, so a thermal printer gets sharp edges a scanner reads.
export async function printBarcodeLabels(labels: Label[], size = getLabelSize()) {
 const imgs = await Promise.all(labels.map(async l => { const b = await barsOf(l.qr); return b ? barSvg(b) : ''; }));
 const pt = Math.max(5, Math.min(10, Math.min(size.w, size.h) / 4));
 const body = labels.map((l, i) => `<div class="l"><div class="h"><b>${esc(l.title)}</b>${l.lines.length ? `<span>${esc(l.lines.join(' · '))}</span>` : ''}</div>${imgs[i]}</div>`).join('');
 printPage('Barcode labels', `@page{size:${size.w}mm ${size.h}mm;margin:0}*{box-sizing:border-box;margin:0}body{font:${pt}pt Inter,Arial,sans-serif;color:#000}
.l{width:${size.w}mm;height:${size.h}mm;padding:${size.m}mm;display:flex;flex-direction:column;justify-content:space-between;align-items:center;overflow:hidden;break-after:page}
.h{width:100%;text-align:center;min-width:0}b{display:block;font-size:1.05em;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}span{display:block;font-size:0.85em;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
svg{width:100%;max-height:70%;flex:1 1 auto;min-height:0}`, body);
}
/** Download barcode: the record's QR code value as a barcode in the company's look, a PNG (drawn 3 times its own size, for
 * printing) named after it. */
export function downloadBarcode(r: Pick<ERPRecord,'qrCode'|'code'>, overrideCode?: string, fileBase?: string) {
 const text = overrideCode || r.qrCode || r.code;
 return downloading(`barcode:${text}`, async () => {
  const b = await barsOf(text); if (!b) return;
  const { w, h } = barSize(b);
  saveFile(await svgPng(barSvg(b), w * 3, h * 3), `${fileBase || text}-barcode.png`);
 });
}
/** Download QR code: the record's QR code (or custom payload) in the company's look, a 1200 px PNG named after it. */
export function downloadQr(r: Pick<ERPRecord,'qrCode'|'code'>, overrideCode?: string, fileBase?: string) {
 const text = overrideCode || r.qrCode || r.code;
 return downloading(`qr:${text}`, async () => {
  const svg = qrSvg(text, undefined, text), [, vw, vh] = /viewBox="0 0 ([\d.]+) ([\d.]+)"/.exec(svg) ?? [];
  saveFile(await svgPng(svg, 1200, 1200 * (+vh / +vw || 1)), `${fileBase || text}-qr.png`);
 });
}
export const esc = (s: string) => s.replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]!));
// SVG stays sharp at any size, which small labels and thermal printers need for a QR code that scans.
const qrCode = (text: string) => qrSvg(text);
// Prints through a hidden frame, so the app page stays as it is. A page of plain HTML goes straight to the print dialog: no PDF to
// build first, and no PDF viewer to open it. ready runs once the page is laid out, before it prints (to fit text, size pages).
export function printPage(title: string, style: string, body: string, ready?: (page: Document) => void) {
 const frame = Object.assign(document.createElement('iframe'), { title });
 frame.style.cssText = 'position:fixed;width:0;height:0;border:0;visibility:hidden';
 frame.srcdoc = `<!doctype html><html><head><meta charset="utf-8"><style>${style}</style></head><body>${body}</body></html>`;
 frame.onload = () => { ready?.(frame.contentDocument!); frame.contentWindow!.onafterprint = () => frame.remove(); frame.contentWindow!.print(); setTimeout(() => frame.remove(), 60000); };
 document.body.append(frame);
}
// A label with only a name prints it as large as the space beside the QR code allows.
const fitNames = (page: Document) => page.querySelectorAll<HTMLElement>('.name').forEach(box => {
 for (let pt = 60; pt > 5 && (box.scrollHeight > box.clientHeight || box.scrollWidth > box.clientWidth); pt--) box.style.fontSize = `${pt}pt`;
});
// One label per page: side by side on a wide label, one above the other on a tall one, with the margin all round.
export async function printLabels(labels: Label[], size = getLabelSize()) {
 const codes = await Promise.all(labels.map(l => qrCode(l.qr)));
 const wide = size.w >= size.h;
 const pt = Math.max(5, Math.min(11, Math.min(size.w, size.h) / 4));
 const body = labels.map((l, i) => `<div class="l">${codes[i]}<div class="t${l.lines.length ? '' : ' name'}"><b>${esc(l.title)}</b>${l.lines.map(x => `<span>${esc(x)}</span>`).join('')}</div></div>`).join('');
 printPage('Labels', `@page{size:${size.w}mm ${size.h}mm;margin:0}*{box-sizing:border-box;margin:0}body{font:${pt}pt Inter,Arial,sans-serif;color:#000}
.l{width:${size.w}mm;height:${size.h}mm;padding:${size.m}mm;display:flex;flex-direction:${wide ? 'row' : 'column'};gap:${size.m}mm;align-items:center;overflow:hidden;break-after:page}
svg{flex:none;${wide ? 'height:100%;max-width:55%' : 'width:100%;max-height:60%'};aspect-ratio:1}.t{display:flex;flex-direction:column;min-width:0;overflow:hidden;${wide ? '' : 'width:100%;text-align:center'}}
b{font-size:1.15em;overflow-wrap:anywhere}span{white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.name{flex:1;min-height:0;align-self:stretch;justify-content:center;text-align:center;font-size:60pt;line-height:1.1}.name b{font-size:1em;overflow-wrap:normal}`, body, fitNames);
}
// A rack label at the size in Settings, one rack per page. A big one (4 × 6 inch, the shipping-label size) has the rack name
// large, its QR code, and every kind of product kept on it with touches and weight; a small one has the QR code and the name.
export async function printRackSheets(racks: ERPRecord[], products: ERPRecord[] = [], size = getLabelSize('rack')) {
 if (!racks.length) return;
 if (!fullRackLabel(size)) return printLabels(racks.map(r => ({ qr: r.qrCode || r.code, title: r.name, lines: [] })), size);
 const codes = await Promise.all(racks.map(r => qrCode(r.qrCode || r.code)));
 // A rack keeps products of its own metal alone, so a product that was not given has the rack's.
 const metalOf = (id: string, r: ERPRecord) => products.find(p => p.id === id)?.metal || r.metal;
 const pages = racks.map((r, i) => {
  // One row per product, with each touch it is kept at on this rack.
  // An imitation metal's lines have no touch (0): they list pieces instead.
  const byProduct = new Map<string, { name: string; touches: string[]; weight: number; pieces: number }>();
  for (const item of r.rackItems) {
   const row = byProduct.get(item.productId) ?? { name: item.productName, touches: [], weight: 0, pieces: 0 };
   if (item.touchBps) row.touches.push(percent(item.touchBps));
   row.weight += item.weightMg; row.pieces += item.pieces ?? 0; byProduct.set(item.productId, row);
  }
  const rows = [...byProduct.entries()].map(([id, p]) => `<tr><td><b>${esc(p.name)}</b>${metalOf(id, r) ? ` <i>${esc(metalOf(id, r))}</i>` : ''}<br><small>${esc(p.touches.length ? p.touches.join(', ') : `${p.pieces} pcs`)}</small></td><td>${esc(grams(p.weight))}</td></tr>`).join('');
  const small = byProduct.size > 8 ? ' small' : '';
  return `<section class="s${small}"><h1>${esc(r.name)}</h1>${codes[i]}<p class="code">${esc(r.qrCode || r.code)}</p>
<div class="sum"><span>${byProduct.size} product${byProduct.size === 1 ? '' : 's'}</span><span>${r.boxWeightMg ? `Box ${esc(grams(r.boxWeightMg))} · ` : ''}Total ${esc(grams(r.weightMg))}</span></div>
<table><thead><tr><th>Product type · purity</th><th>Weight</th></tr></thead><tbody>${rows || '<tr><td colspan="2">Empty rack</td></tr>'}</tbody></table></section>`;
 }).join('');
 printPage('Rack labels', `@page{size:${size.w}mm ${size.h}mm;margin:0}*{box-sizing:border-box;margin:0}body{font:9pt Inter,Arial,sans-serif;color:#000}
.s{width:${size.w}mm;height:${size.h}mm;padding:${size.m}mm;display:flex;flex-direction:column;align-items:center;overflow:hidden;break-after:page}
h1{font-size:34pt;line-height:1.05;font-weight:800;text-align:center;overflow-wrap:anywhere;max-height:30mm;overflow:hidden}
svg{flex:none;width:58mm;height:58mm;margin-top:3mm}.code{font:600 11pt monospace;letter-spacing:.5pt;margin-top:1mm}
.sum{display:flex;justify-content:space-between;width:100%;border-top:.6mm solid #000;margin-top:3mm;padding-top:1.5mm;font-weight:700;font-size:10pt}
table{width:100%;border-collapse:collapse;margin-top:1.5mm}th{text-align:left;font-size:7.5pt;border-bottom:.3mm solid #000;padding:.8mm 0}th:last-child,td:last-child{text-align:right;white-space:nowrap}
td{padding:1mm 0;border-bottom:.2mm solid #999;vertical-align:top}small{font-size:7.5pt}i{font-style:normal;font-size:7.5pt;border:.2mm solid #000;padding:0 .8mm}
.small h1{font-size:26pt}.small svg{width:44mm;height:44mm}.small td{font-size:7.5pt;padding:.5mm 0}`, pages);
}
