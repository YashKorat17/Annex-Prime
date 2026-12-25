import { jsPDF } from 'jspdf';
import { autoTable, type RowInput } from 'jspdf-autotable';
import { preparing } from './waiting.svelte';
import { imageData, loadFonts, safeText, withFonts, type PDFImage } from './pdf';
import { fitOf, logoBox } from './logofit';
import { logoOf, printAccents, type Company, type PrintAccent } from './types';
// The PDF Maker's brochure: a cover, then products and CAD designs with their photo and facts in one of four styles (cards, a list,
// photos alone, a price list), so many to a page, under headings when they are grouped. What a card says is worked out by the page (PdfMaker.svelte); this file only lays it out.

/** One card: its photos are addresses, or pictures made in the browser (a drawn CAD file). section is the heading it goes under. */
export interface BrochureItem { id: string; title: string; section: string; facts: [string, string][]; notes: string; photos: (string | Blob)[] }
/** cards: the photo above its details. list: one under another, the photo beside its details. photos: a gallery with the name and code
 * alone. table: a price list, a line each with a small photo and a column for each detail. */
export type BrochureStyle = 'cards' | 'list' | 'photos' | 'table';
/** link: the address of the brochure's page (its dynamic link), said on every page of the PDF. photos: how many of an item's photos show; 0 leaves it to the room there is (one, or up to five with one or two to a page). */
export interface BrochureLook { style: BrochureStyle; photos: number; title: string; subtitle: string; paper: 'A4' | 'A5'; wide: boolean; per: number; accent: PrintAccent; cover: boolean; fill: boolean; contact: boolean; link?: string }
/** Cards across and down a page, upright and on its side, by how many a page holds. */
export const brochureGrids: Record<number, { tall: [number, number]; wide: [number, number] }> = {
 1: { tall: [1, 1], wide: [1, 1] }, 2: { tall: [1, 2], wide: [2, 1] }, 4: { tall: [2, 2], wide: [2, 2] }, 6: { tall: [2, 3], wide: [3, 2] }, 9: { tall: [3, 3], wide: [3, 3] }, 12: { tall: [3, 4], wide: [4, 3] },
};
// A list has its items one under another, side by side only where a page on its side has the room.
const listGrids: typeof brochureGrids = {
 1: { tall: [1, 1], wide: [1, 1] }, 2: { tall: [1, 2], wide: [1, 2] }, 4: { tall: [1, 4], wide: [1, 4] }, 6: { tall: [1, 6], wide: [2, 3] }, 9: { tall: [1, 9], wide: [3, 3] }, 12: { tall: [2, 6], wide: [3, 4] },
};
const papers = { A4: [210, 297], A5: [148, 210] } as const;
const sheetOf = (o: BrochureLook) => { const [w, h] = papers[o.paper]; return o.wide ? { W: h, H: w } : { W: w, H: h }; };
const gridOf = (o: BrochureLook) => { const grids = o.style === 'list' ? listGrids : brochureGrids, g = grids[o.per] ?? grids[6]; return o.wide ? g.wide : g.tall; };
// Unless the look says how many, one or two to a page have room for more of a product's photos under the first. A price list has one.
const photosShown = (o: BrochureLook) => o.style === 'table' ? 1 : o.photos || (o.per <= 2 ? 5 : 1);

// ---------- photos ----------
// Each photo is read once and kept as JPEG bytes no larger than its place on paper needs (200 dots an inch), so the PDF stays small
// and making it again after a change of looks waits for nothing. forgetPhotos lets them go when the page closes.
interface Kept { size: number; image: PDFImage | null }
const kept = new Map<string | Blob, Kept>();
let named = 0;
export const forgetPhotos = () => kept.clear();
// The server takes 600 requests a minute from a person and blocks a browser that floods it, so a brochure of hundreds of photos asks
// for at most 360 in any minute and leaves the rest to the app.
const perMinute = 360, asked: number[] = [];
async function turn(stopped: () => boolean) {
 while (!stopped()) {
  const now = Date.now();
  while (asked.length && now - asked[0] > 60000) asked.shift();
  if (asked.length < perMinute) { asked.push(now); return; }
  await new Promise(done => setTimeout(done, 500));
 }
}
async function readPhoto(src: string | Blob, size: number, stopped: () => boolean): Promise<PDFImage | null> {
 try {
  let blob: Blob;
  if (typeof src === 'string') { await turn(stopped); if (stopped()) return null; const res = await fetch(src, { credentials: 'same-origin' }); if (!res.ok) return null; blob = await res.blob(); } else blob = src;
  const bmp = await createImageBitmap(blob, { imageOrientation: 'from-image' });
  const k = Math.min(1, size / Math.max(bmp.width, bmp.height));
  const canvas = Object.assign(document.createElement('canvas'), { width: Math.max(1, Math.round(bmp.width * k)), height: Math.max(1, Math.round(bmp.height * k)) });
  const g = canvas.getContext('2d');
  if (!g) return null;
  g.imageSmoothingQuality = 'high'; g.fillStyle = '#fff'; g.fillRect(0, 0, canvas.width, canvas.height); g.drawImage(bmp, 0, 0, canvas.width, canvas.height); bmp.close();
  const out = await new Promise<Blob | null>(done => canvas.toBlob(done, 'image/jpeg', 0.86));
  return out && { data: new Uint8Array(await out.arrayBuffer()), width: canvas.width, height: canvas.height, alias: `brochure-${++named}` };
 } catch { return null; }
}
/** Reads the photos a brochure shows, four at a time; told hears how many are done, and stopped ends it early. A photo that cannot be
 * read is tried again the next time; the brochure shows its initials meanwhile. */
export async function loadPhotos(items: BrochureItem[], look: BrochureLook, told: (done: number, total: number) => void, stopped: () => boolean) {
 const { W } = sheetOf(look), size = look.style === 'table' ? 400 : Math.min(1600, Math.max(640, Math.round(W / gridOf(look)[0] / 25.4 * 200)));
 const todo = [...new Set(items.flatMap(i => i.photos.slice(0, photosShown(look))))].filter(src => { const k = kept.get(src); return !k?.image || k.size < size; });
 let at = 0, done = 0;
 told(0, todo.length);
 await Promise.all(Array.from({ length: 4 }, async () => {
  while (at < todo.length && !stopped()) { const src = todo[at++], image = await readPhoto(src, size, stopped); if (image || !kept.get(src)?.image) kept.set(src, { size, image }); told(++done, todo.length); }
 }));
}

// ---------- the pages ----------
const line = 0.3528 * 1.3; // a point of type in mm, with the space between lines
interface Row { text: string; label: string; size: number; bold: boolean; soft: boolean; gap: number }
const heightOf = (rows: Row[]) => rows.reduce((h, r) => h + r.gap + r.size * line, 0);
const within = (rows: Row[], h: number) => { const out: Row[] = []; let y = 0; for (const r of rows) { y += r.gap + r.size * line; if (y > h + 0.01) break; out.push(r); } return out; };

async function drawBrochure(items: BrochureItem[], look: BrochureLook, company: Company) {
 const [face, logo] = await Promise.all([loadFonts(), imageData(logoOf(company), fitOf(company.logoFit))]);
 const { W, H } = sheetOf(look), [cols, rows] = gridOf(look), M = look.paper === 'A5' ? 9 : 12, gap = look.paper === 'A5' ? 4 : 5, inner = W - 2 * M;
 const doc = withFonts(new jsPDF({ unit: 'mm', format: [W, H], orientation: W > H ? 'landscape' : 'portrait', compress: true, putOnlyUsedFonts: true }), face);
 const title = safeText(look.title).trim() || 'Product brochure', subtitle = safeText(look.subtitle).trim(), business = safeText(company.name);
 doc.setProperties({ title, subject: business, author: business, creator: 'AnnexOne' });
 const accent = (printAccents[look.accent] ?? printAccents['']).rgb, tint = accent.map(v => Math.round(255 - (255 - v) * 0.1)) as [number, number, number], pale = accent.map(v => Math.round(255 - (255 - v) * 0.45)) as [number, number, number];
 const contact = [company.phone, company.email, [company.city, company.state].filter(Boolean).join(', ')].map(v => safeText(v).trim()).filter(Boolean).join('  ·  ');
 const pen = (size: number, bold = false, rgb: readonly [number, number, number] = [23, 23, 23]) => { doc.setFont('Inter', bold ? 'bold' : 'normal'); doc.setFontSize(size); doc.setTextColor(...rgb); };
 const soft = [115, 115, 115] as const;
 /** The brochure's dynamic link, to click, where the file is read on a screen. */
 const linked = (x: number, y: number) => { if (look.link) doc.textWithLink(`Always up to date: ${look.link.replace(/^https?:\/\//, '')}`, x, y, { url: look.link }); };
 // Text in the font and size set, on at most so many lines; what is left out ends in dots.
 const wrap = (text: string, w: number, most: number) => {
  const all = doc.splitTextToSize(safeText(text).trim(), w) as string[];
  if (all.length <= most) return all;
  let last = all[most - 1];
  while (last && doc.getTextWidth(`${last}…`) > w) last = last.slice(0, -1);
  return [...all.slice(0, most - 1), `${last.trimEnd()}…`];
 };
 const image = (src?: string | Blob) => src === undefined ? null : kept.get(src)?.image ?? null;
 /** A photo in its frame: filling it, the edges cut off, or whole in the middle of it. Without one, the item's initials. */
 function frame(src: string | Blob | undefined, x: number, y: number, w: number, h: number, name: string) {
  const p = image(src);
  if (w <= 0 || h <= 0) return;
  if (!p) {
   doc.setFillColor(...tint); doc.rect(x, y, w, h, 'F');
   const letters = safeText(name).split(/\s+/).map(v => v[0] ?? '').join('').slice(0, 2).toUpperCase();
   pen(Math.min(60, Math.min(w, h) * 0.9), true, pale); doc.text(letters, x + w / 2, y + h / 2, { align: 'center', baseline: 'middle' });
   return;
  }
  // A drawn CAD file is always shown whole: cutting its edges off would cut the piece.
  const fill = look.fill && typeof src === 'string', k = (fill ? Math.max : Math.min)(w / p.width, h / p.height), iw = p.width * k, ih = p.height * k;
  if (fill) { doc.saveGraphicsState(); doc.rect(x, y, w, h, null); doc.clip(); doc.discardPath(); }
  doc.addImage(p.data, 'JPEG', x + (w - iw) / 2, y + (h - ih) / 2, iw, ih, p.alias);
  if (fill) doc.restoreGraphicsState();
 }
 /** An item's first photo and, where there is room, a row of its others under it. */
 function photos(it: BrochureItem, x: number, y: number, w: number, h: number) {
  const more = it.photos.slice(1, photosShown(look)).filter(p => image(p)), room = more.length ? Math.min(h * 0.22, (w - 2 * 3) / 4) : 0;
  // Stamps smaller than this show nothing: the first photo has the whole frame then.
  const s = room < 5 ? 0 : room;
  frame(it.photos[0], x, y, w, h - (s ? s + 2 : 0), it.title);
  if (s) more.forEach((p, i) => frame(p, x + i * (s + 2), y + h - s, s, s, it.title));
 }
 /** What a card says, line by line: its name, its facts with their labels in a column, its notes. */
 function wordsOf(item: BrochureItem, w: number): Row[] {
  // A gallery says the name and the code alone.
  const it = look.style === 'photos' ? { ...item, facts: item.facts.filter(f => f[0] === 'Code'), notes: '' } : item;
  const big = Math.min(16, Math.max(7.5, w * 0.085 + 2.6)), size = Math.max(6.5, big * 0.8), most = look.per === 1 ? 14 : look.per === 2 ? 8 : 3, out: Row[] = [];
  pen(big, true);
  wrap(it.title, w, 2).forEach(text => out.push({ text, label: '', size: big, bold: true, soft: false, gap: 0 }));
  pen(size);
  const column = Math.min(w * 0.42, Math.max(0, ...it.facts.map(f => doc.getTextWidth(f[0]))) + 2.5);
  it.facts.forEach(([label, value], i) => { pen(size); wrap(value, w - column, most).forEach((text, k) => out.push({ text, label: k ? ' ' : label, size, bold: false, soft: false, gap: k ? 0 : i ? size * 0.05 : size * 0.16 })); });
  if (it.notes) { pen(size); wrap(it.notes, w, most).forEach((text, k) => out.push({ text, label: '', size, bold: false, soft: true, gap: k ? 0 : size * 0.16 })); }
  return out;
 }
 function words(list: Row[], x: number, y: number, w: number) {
  const labels = list.filter(r => r.label.trim());
  let column = 0;
  if (labels.length) { pen(labels[0].size); column = Math.min(w * 0.42, Math.max(...labels.map(r => doc.getTextWidth(r.label))) + 2.5); }
  for (const r of list) {
   y += r.gap + r.size * line;
   const base = y - r.size * line * 0.26;
   if (r.label.trim()) { pen(r.size, false, soft); doc.text(r.label, x, base); }
   pen(r.size, r.bold, r.soft ? soft : [23, 23, 23]); doc.text(r.text, r.label ? x + column : x, base);
  }
 }

 // ---------- the cover ----------
 /** The logo and the business's name side by side, at most so high. */
 function letterhead(x: number, y: number, w: number, h: number, size: number) {
  let at = x;
  if (logo) { const [lw, lh] = logoBox(fitOf(company.logoFit), logo.width / logo.height), k = Math.min(1.4, h / lh); doc.addImage(logo.data, 'JPEG', x, y + (h - lh * k) / 2, lw * k, lh * k, logo.alias); at += lw * k + 4; }
  pen(size, true); const name = wrap(business, x + w - at, 2); doc.text(name, at, y + h / 2 - (name.length - 1) * size * line / 2, { baseline: 'middle', lineHeightFactor: 1.2 });
 }
 if (look.cover) {
  const hero = items.map(i => ({ src: i.photos[0], name: i.title })).filter(p => image(p.src)).slice(0, 4);
  // Upright: the photos above, the coloured block with the title below. On its side: the block left, the photos right.
  const block = look.wide ? { x: 0, y: 0, w: W * 0.4, h: H } : { x: 0, y: H * (hero.length ? 0.64 : 0.3), w: W, h: H * (hero.length ? 0.36 : 0.7) };
  const x = look.wide ? block.w + M : M, w = W - x - M, top = M + 26, h = (look.wide ? H - M : block.y - gap) - top;
  letterhead(x, M, w, 20, look.paper === 'A5' ? 13 : 17);
  const g = 2.5, half = (w - g) / 2, high = (h - g) / 2;
  const places = hero.length === 1 ? [[0, 0, w, h]] : hero.length === 2 ? [[0, 0, half, h], [half + g, 0, half, h]] : hero.length === 3 ? [[0, 0, half, h], [half + g, 0, half, high], [half + g, high + g, half, high]] : [[0, 0, half, high], [half + g, 0, half, high], [0, high + g, half, high], [half + g, high + g, half, high]];
  hero.forEach((p, i) => frame(p.src, x + places[i][0], top + places[i][1], places[i][2], places[i][3], p.name));
  doc.setFillColor(...accent); doc.rect(block.x, block.y, block.w, block.h, 'F');
  const white = [255, 255, 255] as const, bw = block.w - 2 * M, big = look.paper === 'A5' ? 22 : 30;
  let y = block.y + M + 4;
  pen(big, true, white); const name = wrap(title, bw, 3); doc.text(name, M, y, { baseline: 'top', lineHeightFactor: 1.15 }); y += name.length * big * 0.3528 * 1.15 + 3;
  if (subtitle) { pen(big * 0.43, false, white); doc.text(wrap(subtitle, bw, 3), M, y, { baseline: 'top', lineHeightFactor: 1.35 }); }
  pen(big * 0.33, false, white); const foot = [new Date().toLocaleDateString('en-IN', { month: 'long', year: 'numeric' }), ...(look.contact && contact ? wrap(contact, bw, 3) : [])];
  doc.text(foot, M, block.y + block.h - M - (foot.length - 1) * big * 0.33 * 0.3528 * 1.4, { lineHeightFactor: 1.4 });
  pen(big * 0.24, false, white); linked(M, block.y + block.h - M + 5);
 }

 // ---------- the cards ----------
 // First which rows of cards and headings go on which page, then the drawing: every page holds the same number of rows of cards, and
 // they share the height its headings leave. A heading is said again on the page its cards run on to.
 type Strip = { head: string; count: number } | { cards: BrochureItem[] };
 const groups = new Map<string, BrochureItem[]>();
 for (const it of items) { const g = groups.get(it.section); if (g) g.push(it); else groups.set(it.section, [it]); }
 const pages: Strip[][] = [];
 let page: Strip[] = [], on = 0;
 for (const [head, list] of groups) for (let i = 0; i < list.length; i += cols) {
  if (on === rows) { pages.push(page); page = []; on = 0; }
  if (head && (!i || !page.length)) page.push({ head, count: list.length });
  page.push({ cards: list.slice(i, i + cols) }); on++;
 }
 if (page.length) pages.push(page);
 const small = look.paper === 'A5' ? 6.5 : 7.5, headH = look.paper === 'A5' ? 8 : 9.5, cw = (inner - gap * (cols - 1)) / cols;
 /** The top and foot of a page; what follows starts at the height it answers. */
 function dress(n: number, total: number) {
  let y = M;
  if (!n && !look.cover) {
   // Without a cover the first page starts with the business, the title and the line under it.
   letterhead(M, y, inner * 0.45, 18, look.paper === 'A5' ? 10 : 13);
   pen(look.paper === 'A5' ? 12 : 16, true, accent); const name = wrap(title, inner * 0.5, 2); doc.text(name, W - M, y + 1, { align: 'right', baseline: 'top', lineHeightFactor: 1.15 });
   if (subtitle) { pen(small + 1, false, soft); doc.text(wrap(subtitle, inner * 0.5, 1), W - M, y + 2.5 + name.length * (look.paper === 'A5' ? 12 : 16) * 0.3528 * 1.15, { align: 'right', baseline: 'top' }); }
   y += 20;
  } else {
   pen(small, true); doc.text(wrap(title, inner * 0.6, 1), M, y + 2.5);
   pen(small, false, soft); doc.text(wrap(business, inner * 0.38, 1), W - M, y + 2.5, { align: 'right' });
   y += 4.5;
  }
  doc.setDrawColor(...accent); doc.setLineWidth(0.4); doc.line(M, y, W - M, y);
  pen(small, false, soft); if (look.contact && contact) doc.text(wrap(contact, inner - 20, 1), M, H - M); doc.text(`${n + 1} / ${total}`, W - M, H - M, { align: 'right' });
  linked(M, H - M + 3.6);
  return y + 4;
 }
 const filename = `${title.replace(/[^\w.-]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 80) || 'Brochure'}.pdf`;

 // ---------- the price list ----------
 if (look.style === 'table') {
  if (look.cover) doc.addPage([W, H], W > H ? 'landscape' : 'portrait');
  // A column for each detail any item has, in the order the items say them. Lines too small to hold a photo grow no further.
  const labels = [...new Set(items.flatMap(i => i.facts.map(f => f[0])))], size = look.paper === 'A5' ? 6.5 : labels.length > 6 && !look.wide ? 7 : 8;
  const first = look.cover ? M + 8.5 : M + 24, high = Math.max(9, Math.min(42, (H - M - 5 - (M + 8.5) - 10) / look.per)), side = Math.min(high - 2, inner * 0.2);
  const body: RowInput[] = [], of: (BrochureItem | null)[] = [];
  for (const [head, list] of groups) {
   if (head) { body.push([{ content: safeText(head), colSpan: labels.length + 2, styles: { fontStyle: 'bold', fontSize: size + 1.5, fillColor: tint, minCellHeight: 0 } }]); of.push(null); }
   for (const it of list) { const say = new Map(it.facts); body.push(['', safeText([it.title, it.notes].filter(Boolean).join('\n')), ...labels.map(l => safeText(say.get(l) ?? ''))]); of.push(it); }
  }
  autoTable(doc, {
   startY: first, margin: { left: M, right: M, top: M + 8.5, bottom: M + 5 }, theme: 'grid', rowPageBreak: 'avoid',
   head: [['', 'Name', ...labels.map(safeText)]], body,
   styles: { font: 'Inter', fontSize: size, cellPadding: 1.2, textColor: 23, lineColor: 224, lineWidth: 0.2, valign: 'middle', overflow: 'linebreak', minCellHeight: high },
   headStyles: { fillColor: [...accent] as [number, number, number], textColor: 255, fontStyle: 'bold', minCellHeight: 0 },
   columnStyles: { 0: { cellWidth: side + 2 }, 1: { fontStyle: 'bold', minCellWidth: inner * 0.2 } },
   didDrawCell: d => { const it = d.section === 'body' && !d.column.index ? of[d.row.index] : null; if (it) frame(it.photos[0], d.cell.x + 1, d.cell.y + (d.cell.height - side) / 2, d.cell.width - 2, side, it.title); },
  });
  const skip = look.cover ? 1 : 0, total = doc.getNumberOfPages() - skip;
  for (let n = 0; n < total; n++) { doc.setPage(n + 1 + skip); dress(n, total); }
  return { document: doc, filename };
 }

 pages.forEach((strips, n) => {
  if (n || look.cover) doc.addPage([W, H], W > H ? 'landscape' : 'portrait');
  let y = dress(n, pages.length);
  const bottom = H - M - 5;
  const heads = strips.filter(s => 'head' in s).length, ch = (bottom - y - heads * headH - (rows - 1) * gap) / rows;
  for (const strip of strips) {
   if ('head' in strip) {
    doc.setFillColor(...accent); doc.rect(M, y + 0.6, 1.2, headH - 4.6, 'F');
    pen(small + 1, false, soft); const count = String(strip.count), cwidth = doc.getTextWidth(count); doc.text(count, W - M, y + (headH - 3.4) / 2, { align: 'right', baseline: 'middle' });
    pen(headH + 1.5, true); doc.text(wrap(strip.head, inner - cwidth - 8, 1), M + 3.5, y + (headH - 3.4) / 2, { baseline: 'middle' });
    y += headH; continue;
   }
   // A list, and a card much wider than high, has its photo beside its words, any other above them; one row's cards keep one height
   // for the photo. A list of one or two to a page is high: its photo stops short of a tall strip.
   const pad = Math.min(4, cw * 0.05), beside = look.style === 'list' || (look.style !== 'photos' && cw > ch * 1.3), pw = beside ? Math.min(cw * 0.5, ch * 1.25) : cw;
   const said = strip.cards.map(it => within(wordsOf(it, beside ? cw - pw - 2 * pad : cw - 2 * pad), beside ? ch - 2 * pad : ch * 0.58 - 2 * pad));
   const ph = beside ? look.style === 'list' ? Math.min(ch, pw * 1.3) : ch : ch - Math.max(...said.map(heightOf)) - 2 * pad;
   strip.cards.forEach((it, i) => {
    const x = M + i * (cw + gap);
    photos(it, x, y, pw, ph);
    if (beside) words(said[i], x + pw + pad, y + pad, cw - pw - 2 * pad); else words(said[i], x + pad, y + ph + pad, cw - 2 * pad);
    doc.setDrawColor(224, 224, 224); doc.setLineWidth(0.2); doc.rect(x, y, cw, ch, 'S');
   });
   y += ch + gap;
  }
 });
 return { document: doc, filename };
}

/** Makes the PDF, with the "Preparing PDF" panel over the page meanwhile. loadPhotos goes first. */
export const buildBrochure = preparing(drawBrochure);
