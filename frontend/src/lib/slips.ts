import { esc, printPage } from './labels';
import type { EmployeeStatement } from './statement';
import { dateLabel, grams, landscapeOf, money, printOf, today, workDetail, type Company, type ERPRecord, type LabelSize } from './types';

/** Work pay slips: one an employee, with the works in the period, what was paid, and what is to pay now. They print as plain HTML
 * through a hidden frame, straight to the print dialog, on any of three printers: a normal one (the company's page size, slips one
 * under the other to cut apart), a thermal receipt printer (an 80 or 58 mm roll, each slip a page as long as itself, so the printer
 * cuts between them) or a label printer (one employee a label, at the size in Settings → Labels). */
export type SlipPrinter = 'normal' | 'thermal' | 'label';
export const slipPrinters: { id: SlipPrinter; label: string; note: string }[] = [
 { id: 'normal', label: 'Normal printer', note: 'Slips one under the other on your page size, to cut apart.' },
 { id: 'thermal', label: 'Thermal printer', note: 'A receipt roll, each slip as long as it needs.' },
 { id: 'label', label: 'Label printer', note: 'One employee a label.' },
];
export type SlipRoll = 80 | 58;
/** each: list every work (else each template's works added up, as a label too small for the list prints anyway). */
export interface SlipChoice { printer: SlipPrinter; roll: SlipRoll; each: boolean }
export interface Slip { employee: ERPRecord; statement: EmployeeStatement; period: string }

// The printer chosen is kept per browser, like label sizes: each counter has its own printer.
const key = 'annexprime-pay-slips';
export function slipChoice(): SlipChoice {
 try {
  const s = JSON.parse(localStorage.getItem(key) || 'null');
  if (s && ['normal', 'thermal', 'label'].includes(s.printer)) return { printer: s.printer, roll: s.roll === 58 ? 58 : 80, each: s.each !== false };
 } catch { /* no storage */ }
 return { printer: 'normal', roll: 80, each: true };
}
export function saveSlipChoice(c: SlipChoice) { try { localStorage.setItem(key, JSON.stringify(c)); } catch { /* no storage */ } }

// The balance in plain words for the employee: negative means the business owes them.
const side = (v: number) => v < 0 ? `${money(-v)} to pay` : v > 0 ? `${money(v)} advance` : 'Nil';
const plural = (n: number, word: string) => `${n.toLocaleString('en-IN')} ${word}${n === 1 ? '' : 's'}`;

function slipHTML(c: Company, { employee: e, statement: s, period }: Slip, short: boolean) {
 const day = (d: string) => short ? dateLabel(d).replace(/ \d{4}$/, '') : dateLabel(d);
 const works = s.entries.filter(x => x.kind === 'work');
 const due = -s.closingPaise;
 const rows = works.map(w => `<tr><td class="d">${esc(day(w.date))}</td><td><b>${esc(w.title)}</b>${w.name ? ` · ${esc(w.name)}` : ''}${w.open ? '<i>Unfinished</i>' : ''}<small>${esc([w.reference, workDetail(w.record)].filter(Boolean).join(' · '))}</small></td><td class="n">${w.open && !w.workPaise ? '—' : esc(money(w.workPaise))}</td></tr>`).join('');
 const sums = s.templates.map(t => `<tr><td><b>${esc(t.name)}</b><small>${esc([plural(t.works, 'work'), `weight ${grams(t.weightMg)}`, t.netMg ? `net ${grams(t.netMg)}` : '', t.pieces ? plural(t.pieces, 'piece') : '', t.open ? `${t.open} unfinished` : ''].filter(Boolean).join(' · '))}</small></td><td class="n">${esc(money(t.amountPaise))}</td></tr>`).join('');
 const none = '<tr><td colspan="3" class="none">No work in this period.</td></tr>';
 return `<section class="slip">
<header><b class="co">${esc(c.name)}</b>${c.phone ? `<span>${esc(c.phone)}</span>` : ''}</header>
<h1>Work pay slip</h1>
<div class="who"><b>${esc(e.name)}</b><span>${esc([e.code, e.phones[0]].filter(Boolean).join(' · '))}</span></div>
<div class="when"><span>${esc(period)}</span><span>Printed ${esc(dateLabel(today()))}</span></div>
<table class="works"><thead><tr><th>Date</th><th>Work</th><th class="n">Amount</th></tr></thead><tbody>${rows || none}</tbody></table>
<table class="sum"><thead><tr><th>Work</th><th class="n">Amount</th></tr></thead><tbody>${sums || none}</tbody></table>
<table class="tot"><tbody>
${s.openingPaise ? `<tr><td>Balance before</td><td class="n">${esc(side(s.openingPaise))}</td></tr>` : ''}
<tr><td>Work · ${esc(plural(s.works, 'work'))}${s.open ? ` (${s.open} unfinished)` : ''}</td><td class="n">${esc(money(s.workPaise))}</td></tr>
${s.paidPaise ? `<tr><td>Paid in this period · ${esc(plural(s.wages, 'payment'))}</td><td class="n">− ${esc(money(s.paidPaise))}</td></tr>` : ''}
<tr class="big"><td>${due > 0 ? 'To pay' : due < 0 ? 'Advance taken' : 'To pay'}</td><td class="n">${esc(money(Math.abs(due)))}</td></tr>
</tbody></table>
<footer><span>Received by ${esc(e.name)}</span><span>For ${esc(c.name)}</span></footer>
</section>`;
}

const common = `*{box-sizing:border-box;margin:0;padding:0}body{font-family:Inter,Arial,sans-serif;color:#000;-webkit-print-color-adjust:exact;print-color-adjust:exact}
.slip{display:flex;flex-direction:column;gap:1.6mm;overflow:hidden}
header{display:flex;justify-content:space-between;align-items:baseline;gap:2mm;flex-wrap:wrap;border-bottom:.4mm solid #000;padding-bottom:1mm}
.co{font-size:1.25em;overflow-wrap:anywhere}h1{font-size:1em;text-transform:uppercase;letter-spacing:.08em}
.who,.when{display:flex;justify-content:space-between;gap:2mm;flex-wrap:wrap}.who b{font-size:1.2em;overflow-wrap:anywhere}.when{font-size:.85em}
table{width:100%;border-collapse:collapse}th{font-size:.8em;text-align:left;border-bottom:.3mm solid #000;padding:.5mm .6mm}
td{padding:.7mm .6mm;border-bottom:.15mm solid #888;vertical-align:top;overflow-wrap:anywhere}td small{display:block;font-size:.82em}
.n{text-align:right;white-space:nowrap}.d{white-space:nowrap}.none{text-align:center;padding:2mm}
i{font-style:normal;font-size:.75em;border:.2mm solid #000;padding:0 .6mm;margin-left:1mm;white-space:nowrap}
.tot td{border:0;padding:.4mm .6mm}.tot .big td{font-size:1.3em;font-weight:700;border-top:.4mm solid #000;padding-top:1mm}
footer{display:flex;justify-content:space-between;gap:5mm;margin-top:9mm}footer span{flex:1;border-top:.2mm solid #000;padding-top:.8mm;font-size:.78em;text-align:center}
.sum{display:none}.compact .works{display:none}.compact .sum{display:table}`;

/** Prints the slips on the printer chosen; label is the label size (Settings → Labels, pay slips). */
export function printSlips(c: Company, slips: Slip[], choice: SlipChoice, label: LabelSize) {
 if (!slips.length) return;
 const { printer, roll, each } = choice;
 const narrow = printer !== 'normal';
 const body = slips.map(s => slipHTML(c, s, narrow)).join('').replaceAll('class="slip"', `class="slip${each ? '' : ' compact'}"`);
 const mm = (px: number) => Math.ceil(px * 25.4 / 96) + 1;
 if (printer === 'normal') {
  const p = printOf(c), size = p.pageSize;
  return printPage('Pay slips', `${common}@page{size:${size} ${landscapeOf(p) ? 'landscape' : 'portrait'};margin:10mm}body{font-size:9.5pt}
.slip{border:.3mm solid #000;border-radius:2mm;padding:4mm;margin-bottom:5mm;break-inside:avoid;overflow:visible}.slip+.slip{position:relative}
.slip+.slip::before{content:'';position:absolute;left:-4mm;right:-4mm;top:-3mm;border-top:.3mm dashed #777}`, body);
 }
 if (printer === 'thermal') {
  // What the printer reaches across the roll: 72 mm of an 80 mm roll, 48 mm of a 58 mm one.
  const reach = roll === 58 ? 48 : 72, edge = (roll - reach) / 2;
  return printPage('Pay slips', `${common}@page{size:${roll}mm 200mm;margin:0}body{width:${roll}mm;font-size:${roll === 58 ? 7.4 : 8.6}pt;font-weight:500}
.slip{width:${roll}mm;padding:3mm ${edge}mm 7mm;break-after:page}th,td small{font-weight:600}`, body, page => {
   // Each slip its own page, as long as itself: the printer feeds and cuts no more paper than the slip needs.
   const all = [...page.querySelectorAll<HTMLElement>('.slip')];
   const heights = all.map(s => mm(s.getBoundingClientRect().height));
   all.forEach((s, i) => s.style.setProperty('page', `slip${i}`));
   const style = page.createElement('style');
   style.textContent = `@page{size:${roll}mm ${Math.max(40, ...heights)}mm;margin:0}${heights.map((h, i) => `@page slip${i}{size:${roll}mm ${Math.max(40, h)}mm;margin:0}`).join('')}`;
   page.head.append(style);
  });
 }
 const base = Math.max(6, Math.min(10, Math.min(label.w, label.h) / 10));
 return printPage('Pay slips', `${common}@page{size:${label.w}mm ${label.h}mm;margin:0}body{font-size:${base}pt}
.slip{width:${label.w}mm;height:${label.h}mm;padding:${label.m}mm;break-after:page}footer{margin-top:auto;padding-top:6mm}`, body, page => {
  // A label holds what fits: smaller type first, then the works added up by template, then smaller still.
  for (const s of page.querySelectorAll<HTMLElement>('.slip')) {
   const fits = () => s.scrollHeight <= s.clientHeight + 1;
   const shrink = (min: number) => { for (let pt = base; !fits() && pt >= min; pt -= 0.5) s.style.fontSize = `${pt}pt`; };
   shrink(6.5);
   if (!fits() && !s.classList.contains('compact')) { s.classList.add('compact'); s.style.fontSize = ''; shrink(6.5); }
   if (!fits()) shrink(5);
  }
 });
}
