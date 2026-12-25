import { jsPDF } from 'jspdf';
import { autoTable, type UserOptions } from 'jspdf-autotable';
import { preparing } from './waiting.svelte';
import { grams, imageSrc } from './types';
import { codeDefaults, drawQr } from './codes';
import { designCode, sizeText, stonesTotal, type StorageItem } from './storage';
// A design's PDF sheet (Storage → a file with details → PDF): its name, code and business with the code's QR at the right, then its category, finished weight,
// size (X × Y × Z, whichever were given), stones and description, then its pictures two to a row, each as large as its cell allows.

// jpeg is a picture as the page shows it, drawn on a white canvas so any format the browser opens (WebP, PNG with
// transparency) goes into the PDF as JPEG, at most 1600 pixels on its long side. A picture that does not load is left out.
async function jpeg(id: string): Promise<{ data: string; w: number; h: number } | null> {
 try {
  const res = await fetch(imageSrc(id), { credentials: 'same-origin' });
  if (!res.ok) return null;
  const bmp = await createImageBitmap(await res.blob());
  const k = Math.min(1, 1600 / Math.max(bmp.width, bmp.height));
  const c = document.createElement('canvas'); c.width = Math.max(1, Math.round(bmp.width * k)); c.height = Math.max(1, Math.round(bmp.height * k));
  const g = c.getContext('2d'); if (!g) return null;
  g.fillStyle = '#fff'; g.fillRect(0, 0, c.width, c.height); g.drawImage(bmp, 0, 0, c.width, c.height); bmp.close();
  return { data: c.toDataURL('image/jpeg', 0.88), w: c.width, h: c.height };
 } catch { return null; }
}

async function drawDesignPDF(item: StorageItem, business: string) {
 const s = item.specs ?? {};
 const pics = (await Promise.all((s.images ?? []).map(jpeg))).filter(p => p !== null);
 const doc = new jsPDF({ unit: 'mm', format: 'a4' });
 const W = doc.internal.pageSize.getWidth(), H = doc.internal.pageSize.getHeight(), M = 14, inner = W - 2 * M;
 const after = () => (doc as jsPDF & { lastAutoTable: { finalY: number } }).lastAutoTable.finalY + 5;
 const table = (o: UserOptions) => autoTable(doc, { theme: 'grid', margin: { left: M, right: M }, styles: { fontSize: 9.5, cellPadding: 1.8, lineColor: 210, lineWidth: 0.2, textColor: 20 }, headStyles: { fillColor: 20, textColor: 255 }, ...o });
 let y = M + 4;
 doc.setFont('helvetica', 'bold'); doc.setFontSize(17);
 // The QR code holds the design's ID, so the sheet is found again by scanning it in the CAD Designer.
 const side = 22, top = M - 2;
 drawQr(doc, designCode(item), W - M - side, top, side, codeDefaults); doc.setTextColor(20);
 const name = doc.splitTextToSize(item.name, inner - side - 4) as string[];
 doc.text(name, M, y); y += name.length * 7;
 doc.setFont('helvetica', 'normal'); doc.setFontSize(10); doc.setTextColor(110);
 doc.text(doc.splitTextToSize([designCode(item), business].filter(Boolean).join(' · '), inner - side - 4) as string[], M, y); doc.setTextColor(20); y = Math.max(y + 6, top + side + 3);
 const facts = [['Category', s.category ?? ''], ['Finished weight', s.weightMg ? grams(s.weightMg) : ''], ['Size (X × Y × Z)', sizeText(s)], ['Diamonds and stones', stonesTotal(s)]].filter(r => r[1]);
 if (facts.length) { table({ startY: y, body: facts, theme: 'plain', columnStyles: { 0: { fontStyle: 'bold', cellWidth: 48 } } }); y = after(); }
 if (s.stones?.length) {
  table({ startY: y, head: [['Shape', 'Size', 'Pieces', 'Carat']], body: s.stones.map(r => [r.shape ?? '', r.size ?? '', String(r.pieces ?? 0), r.caratMilli ? (r.caratMilli / 1000).toFixed(3) : '']), columnStyles: { 2: { halign: 'right' }, 3: { halign: 'right' } } });
  y = after();
 }
 if (s.notes) { table({ startY: y, head: [['Description']], body: [[s.notes]] }); y = after(); }
 // Pictures two to a row in square cells, each kept to its own shape and centred; a row that does not fit starts a page.
 const gap = 6, cell = (inner - gap) / 2;
 pics.forEach((p, i) => {
  if (i % 2 === 0 && y + cell > H - M) { doc.addPage(); y = M; }
  const k = Math.min(cell / p.w, cell / p.h), w = p.w * k, h = p.h * k, x = M + (i % 2) * (cell + gap);
  doc.setDrawColor(220); doc.rect(x, y, cell, cell);
  doc.addImage(p.data, 'JPEG', x + (cell - w) / 2, y + (cell - h) / 2, w, h);
  if (i % 2 === 1 || i === pics.length - 1) y += cell + gap;
 });
 return { document: doc, filename: `${(s.code || item.name).replace(/[^\w.-]+/g, '_')}.pdf` };
}

export const exportDesignPDF = preparing(async (item: StorageItem, business: string) => { const r = await drawDesignPDF(item, business); r.document.save(r.filename); });
