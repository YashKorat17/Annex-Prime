import QRCode from 'qrcode';
import { grams, percent, stockTotal, type ERPRecord } from './types';
// Label size is kept per browser: each computer has its own label printer.
export interface LabelSize { w: number; h: number }
export const labelPresets: { name: string; w: number; h: number }[] = [
 { name: '50 × 25 mm', w: 50, h: 25 }, { name: '25 × 50 mm', w: 25, h: 50 }, { name: '60 × 40 mm (6 × 4 cm)', w: 60, h: 40 }, { name: '40 × 60 mm (4 × 6 cm)', w: 40, h: 60 },
 { name: '38 × 25 mm', w: 38, h: 25 }, { name: '50 × 30 mm', w: 50, h: 30 }, { name: '75 × 50 mm', w: 75, h: 50 }, { name: '100 × 50 mm', w: 100, h: 50 }, { name: '100 × 150 mm', w: 100, h: 150 },
];
const key = 'annexprime-label-size';
export function getLabelSize(): LabelSize {
 try { const s = JSON.parse(localStorage.getItem(key) || 'null'); if (s && s.w >= 10 && s.h >= 10) return { w: Number(s.w), h: Number(s.h) }; } catch { /* no storage */ }
 return { w: 50, h: 25 };
}
export function setLabelSize(size: LabelSize) { try { localStorage.setItem(key, JSON.stringify(size)); } catch { /* no storage */ } }
export interface Label { qr: string; title: string; lines: string[] }
// The QR value is the record's QR code, so the search box or a scanner opens it. Racks print only as 4 × 6 sheets.
export const productLabel = (p: ERPRecord): Label => ({ qr: p.qrCode || p.code, title: p.name, lines: [p.qrCode || p.code, `${p.metal} · ${grams(stockTotal(p))}`] });
const esc = (s: string) => s.replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]!));
// Prints one label per page at the saved size through a hidden frame, so the app page stays as it is.
export async function printLabels(labels: Label[], size = getLabelSize()) {
 const images = await Promise.all(labels.map(l => QRCode.toDataURL(l.qr, { margin: 1, width: 300 })));
 const wide = size.w >= size.h;
 const pt = Math.max(5, Math.min(11, Math.min(size.w, size.h) / 4));
 const body = labels.map((l, i) => `<div class="l"><img src="${images[i]}" alt=""><div class="t"><b>${esc(l.title)}</b>${l.lines.map(x => `<span>${esc(x)}</span>`).join('')}</div></div>`).join('');
 const frame = Object.assign(document.createElement('iframe'), { title: 'Labels' });
 frame.style.cssText = 'position:fixed;width:0;height:0;border:0;visibility:hidden';
 frame.srcdoc = `<!doctype html><html><head><meta charset="utf-8"><style>@page{size:${size.w}mm ${size.h}mm;margin:0}*{box-sizing:border-box;margin:0}body{font:${pt}pt Inter,Arial,sans-serif;color:#000}
.l{width:${size.w}mm;height:${size.h}mm;padding:1.5mm;display:flex;flex-direction:${wide ? 'row' : 'column'};gap:1.5mm;align-items:center;overflow:hidden;break-after:page}
img{${wide ? 'height:100%' : 'width:100%;max-height:60%'};aspect-ratio:1;object-fit:contain}.t{display:flex;flex-direction:column;min-width:0;overflow:hidden;${wide ? '' : 'width:100%;text-align:center'}}
b{font-size:1.15em;overflow-wrap:anywhere}span{white-space:nowrap;overflow:hidden;text-overflow:ellipsis}</style></head><body>${body}</body></html>`;
 frame.onload = () => { frame.contentWindow!.onafterprint = () => frame.remove(); frame.contentWindow!.print(); setTimeout(() => frame.remove(), 60000); };
 document.body.append(frame);
}
// A 4 × 6 inch rack sheet (101.6 × 152.4 mm, the shipping-label size), one rack per page:
// the rack name large, its QR code, and every kind of product kept on it with touches and weight.
export async function printRackSheets(racks: ERPRecord[], products: ERPRecord[] = []) {
 if (!racks.length) return;
 const images = await Promise.all(racks.map(r => QRCode.toDataURL(r.qrCode || r.code, { margin: 1, width: 600, errorCorrectionLevel: 'M' })));
 const metalOf = (id: string) => products.find(p => p.id === id)?.metal || '';
 const pages = racks.map((r, i) => {
  // One row per product, with each touch it is kept at on this rack.
  const byProduct = new Map<string, { name: string; touches: string[]; weight: number }>();
  for (const item of r.rackItems) {
   const row = byProduct.get(item.productId) ?? { name: item.productName, touches: [], weight: 0 };
   row.touches.push(percent(item.touchBps)); row.weight += item.weightMg; byProduct.set(item.productId, row);
  }
  const rows = [...byProduct.entries()].map(([id, p]) => `<tr><td><b>${esc(p.name)}</b>${metalOf(id) ? ` <i>${esc(metalOf(id))}</i>` : ''}<br><small>${esc(p.touches.join(', '))}</small></td><td>${esc(grams(p.weight))}</td></tr>`).join('');
  const small = byProduct.size > 8 ? ' small' : '';
  return `<section class="s${small}"><h1>${esc(r.name)}</h1><img src="${images[i]}" alt=""><p class="code">${esc(r.qrCode || r.code)}</p>
<div class="sum"><span>${byProduct.size} product${byProduct.size === 1 ? '' : 's'}</span><span>Total ${esc(grams(r.weightMg))}</span></div>
<table><thead><tr><th>Product type · touch</th><th>Weight</th></tr></thead><tbody>${rows || '<tr><td colspan="2">Empty rack</td></tr>'}</tbody></table></section>`;
 }).join('');
 const frame = Object.assign(document.createElement('iframe'), { title: 'Rack sheets' });
 frame.style.cssText = 'position:fixed;width:0;height:0;border:0;visibility:hidden';
 frame.srcdoc = `<!doctype html><html><head><meta charset="utf-8"><style>@page{size:101.6mm 152.4mm;margin:0}*{box-sizing:border-box;margin:0}body{font:9pt Inter,Arial,sans-serif;color:#000}
.s{width:101.6mm;height:152.4mm;padding:6mm;display:flex;flex-direction:column;align-items:center;overflow:hidden;break-after:page}
h1{font-size:34pt;line-height:1.05;font-weight:800;text-align:center;overflow-wrap:anywhere;max-height:30mm;overflow:hidden}
img{width:58mm;height:58mm;margin-top:3mm}.code{font:600 11pt monospace;letter-spacing:.5pt;margin-top:1mm}
.sum{display:flex;justify-content:space-between;width:100%;border-top:.6mm solid #000;margin-top:3mm;padding-top:1.5mm;font-weight:700;font-size:10pt}
table{width:100%;border-collapse:collapse;margin-top:1.5mm}th{text-align:left;font-size:7.5pt;border-bottom:.3mm solid #000;padding:.8mm 0}th:last-child,td:last-child{text-align:right;white-space:nowrap}
td{padding:1mm 0;border-bottom:.2mm solid #999;vertical-align:top}small{font-size:7.5pt}i{font-style:normal;font-size:7.5pt;border:.2mm solid #000;padding:0 .8mm}
.small h1{font-size:26pt}.small img{width:44mm;height:44mm}.small td{font-size:7.5pt;padding:.5mm 0}</style></head><body>${pages}</body></html>`;
 frame.onload = () => { frame.contentWindow!.onafterprint = () => frame.remove(); frame.contentWindow!.print(); setTimeout(() => frame.remove(), 60000); };
 document.body.append(frame);
}
