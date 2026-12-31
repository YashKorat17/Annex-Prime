import { esc, printPage } from './labels';
import type { EmployeeStatement, WorkEntry } from './statement';
import { rateUnits } from './rateunit.svelte';
import { dateLabel, gramRatePaise, grams, landscapeOf, legacyType, money, moneyRate, printOf, sheetOf, today, type Company, type ERPRecord, type LabelSize } from './types';

/** Work pay slips: one an employee, with the works in the period, what was paid, and what is to pay now. They print as plain HTML
 * through a hidden frame, straight to the print dialog, on any of three printers: a normal one (the company's page size, as many
 * slips on a page as what they show lets fit, to cut apart), a thermal receipt printer (an 80 or 58 mm roll, each slip a page as
 * long as itself, so the printer cuts between them) or a label printer (one employee a label, at the size in Settings → Labels).
 * SlipPreview.svelte shows them before they print, laid out by the same code. */
export type SlipPrinter = 'normal' | 'thermal' | 'label';
export const slipPrinters: { id: SlipPrinter; label: string; note: string }[] = [
 { id: 'normal', label: 'Normal printer', note: 'Many slips on your page size, to cut apart.' },
 { id: 'thermal', label: 'Thermal printer', note: 'A receipt roll, each slip as long as it needs.' },
 { id: 'label', label: 'Label printer', note: 'One employee a label.' },
];
export type SlipRoll = 80 | 58;
/** How many slips a page of a normal printer takes: as many as fit (0), or that many in equal parts. */
export const slipCounts = [0, 1, 2, 3, 4, 6, 8, 9, 10, 12];
/** What a slip shows besides the employee's name, by the part of it each stands in (v2.13). Every one can be left out: some shops
 * print the net weight, its rate and the amount alone, others all there is (v2.16: each figure of a work has a box of its own). */
export type SlipField = 'shop' | 'shopPhone' | 'title' | 'code' | 'phone' | 'address' | 'period' | 'printed'
 | 'works' | 'date' | 'template' | 'name' | 'number' | 'weightEach' | 'returnEach' | 'diffEach' | 'piecesEach' | 'netEach' | 'rate' | 'amount' | 'sum'
 | 'opening' | 'pieces' | 'weight' | 'net' | 'work' | 'paid' | 'due' | 'sign';
export const slipFields: { group: string; fields: [key: SlipField, label: string][] }[] = [
 { group: 'Top', fields: [['shop', 'Business name'], ['shopPhone', 'Business phone'], ['title', 'Heading'], ['code', 'Employee code'], ['phone', 'Employee phone'], ['address', 'Employee address'], ['period', 'Period'], ['printed', 'Print date']] },
 { group: 'Each work', fields: [['date', 'Date'], ['template', 'Work'], ['name', 'Work name'], ['number', 'Work number'], ['weightEach', 'Weight'], ['returnEach', 'Return weight'], ['diffEach', 'Difference'], ['piecesEach', 'Pieces'], ['netEach', 'Net weight'], ['rate', 'Rate'], ['amount', 'Amount'], ['sum', 'Total line']] },
 { group: 'Totals', fields: [['opening', 'Balance before'], ['pieces', 'Total pieces'], ['weight', 'Total weight'], ['net', 'Total net weight'], ['work', 'Work amount'], ['paid', 'Paid in this period'], ['due', 'To pay']] },
 { group: 'Bottom', fields: [['sign', 'Signature lines']] },
];
const everyField: SlipField[] = ['works', ...slipFields.flatMap(g => g.fields.map(f => f[0]))];
/** What a slip showed before its parts could be chosen, and shows until someone chooses. */
export const usualFields: SlipField[] = everyField.filter(f => !['address', 'pieces', 'weight', 'net', 'sum'].includes(f));
/** What slips are most often wanted for, each in one press. */
export const slipPresets: { label: string; fields: SlipField[] }[] = [
 { label: 'Usual', fields: usualFields },
 { label: 'Net weight × rate', fields: ['shop', 'period', 'works', 'date', 'template', 'netEach', 'rate', 'amount', 'sum'] },
 { label: 'Amounts only', fields: ['shop', 'period', 'works', 'date', 'template', 'amount', 'sum'] },
 { label: 'Everything', fields: everyField },
];
/** each: list every work (else each template's works added up, as a label too small for the list prints anyway). fields: what shows.
 * count: how many go on a page of a normal printer (slipCounts). */
export interface SlipChoice { printer: SlipPrinter; roll: SlipRoll; each: boolean; fields: SlipField[]; count: number }
export interface Slip { employee: ERPRecord; statement: EmployeeStatement; period: string }

// The printer chosen is kept per browser, like label sizes: each counter has its own printer.
const key = 'annexprime-pay-slips';
export function slipChoice(): SlipChoice {
 try {
  const s = JSON.parse(localStorage.getItem(key) || 'null');
  if (s && ['normal', 'thermal', 'label'].includes(s.printer)) {
   // Before v2.16 one box (detail) stood for every figure of a work, and four things had none and always showed.
   const had: string[] = !Array.isArray(s.fields) ? usualFields : s.v === 2 ? s.fields : [...s.fields, 'shop', 'title', 'template', 'name', ...(s.fields.includes('detail') ? ['weightEach', 'returnEach', 'diffEach', 'piecesEach', 'netEach', 'rate'] : [])];
   return { printer: s.printer, roll: s.roll === 58 ? 58 : 80, each: s.each !== false, count: slipCounts.includes(s.count) ? s.count : 0, fields: everyField.filter(f => had.includes(f)) };
  }
 } catch { /* no storage */ }
 return { printer: 'normal', roll: 80, each: true, count: 0, fields: usualFields };
}
export function saveSlipChoice(c: SlipChoice) { try { localStorage.setItem(key, JSON.stringify({ v: 2, ...c })); } catch { /* no storage */ } }

// The balance in plain words for the employee: negative means the business owes them.
const side = (v: number) => v < 0 ? `${money(-v)} to pay` : v > 0 ? `${money(v)} advance` : 'Nil';
/** Words that stay on one line. */
const whole = (words: string) => words.replace(/ /g, '\u00a0');
const plural = (n: number, word: string) => `${n.toLocaleString('en-IN')} ${word}${n === 1 ? '' : 's'}`;

/** What a rate of a work counts on: the pieces of one row, the net weight, or the weight given out (a Difference work). */
interface Part { by: 'piecesEach' | 'netEach' | 'weightEach'; n: number; paise: number; milli?: number; name: string }
/** One line of a slip's works: a work, or those of one template at the same rates added up. */
interface Line { date: string; title: string; name: string; number: string; works: number; open: number; weightMg: number; returnMg: number; diffMg: number; pieces: number; netMg: number; parts: Part[]; paise: number }

function lineOf(w: WorkEntry): Line {
 const r = w.record, type = legacyType(r.type), back = r.returnMg ?? 0, parts: Part[] = [];
 if (type === 'piece' || type === 'both') for (const p of r.pieceRows ?? []) if (p.pieces) parts.push({ by: 'piecesEach', n: p.pieces, paise: p.ratePaise, milli: p.rateMilli, name: p.name });
 const by = type === 'diff' ? 'weightEach' : type === 'weight' || type === 'both' ? 'netEach' : '', n = by === 'weightEach' ? w.weightMg : w.netMg;
 if (by && n && (r.ratePaise || r.rateMilli)) parts.push({ by, n, paise: r.ratePaise, milli: r.rateMilli, name: '' });
 return { date: w.date, title: w.title, name: w.name, number: w.reference, works: 1, open: Number(w.open), weightMg: w.weightMg, returnMg: back, diffMg: back ? w.weightMg - back : 0, pieces: w.pieces, netMg: w.netMg, parts, paise: w.workPaise };
}
/** The works of one template as one line; those at another rate are a line of their own while the rate shows, so a weight times its rate is
 * still the amount beside them. */
function addUp(lines: Line[], rate: boolean): Line[] {
 const sums = new Map<string, Line>();
 for (const l of lines) {
  const parts = rate ? l.parts : [], k = [l.title, ...parts.map(p => `${p.by} ${p.paise} ${p.milli} ${p.name}`)].join('|'), t = sums.get(k);
  if (!t) { sums.set(k, { ...l, date: '', name: '', number: '', parts: parts.map(p => ({ ...p })) }); continue; }
  for (const f of ['works', 'open', 'weightMg', 'returnMg', 'diffMg', 'pieces', 'netMg', 'paise'] as const) t[f] += l[f];
  parts.forEach((p, i) => { t.parts[i].n += p.n; });
 }
 return [...sums.values()];
}

/** The works of a slip as a table. A figure that is ticked has a column, in the order it is worked out in (net weight × rate = amount), while
 * the slip is wide enough (what is marked f). On a narrow one (tight, as laid out) the same figures stand in a small line under the work's
 * name, below its amount, which gives them the whole width (what is marked t). */
function worksTable(kind: 'works' | 'sum', lines: Line[], s: EmployeeStatement, has: (f: SlipField) => boolean, short: boolean): string {
 const added = kind === 'sum', number = (n: number) => n.toLocaleString('en-IN'), weight = (mg: number) => mg ? grams(mg) : '';
 const count = (p: Part) => p.by === 'piecesEach' ? number(p.n) : grams(p.n), unit = (p: Part) => p.by === 'piecesEach' ? 'pc' : 'g';
 const parts = (l: Line) => has('rate') ? l.parts : [];
 const units = new Set(lines.flatMap(parts).map(unit));
 // With kg chosen in the rate boxes a rate by weight is printed a kg. It then always names its unit, as the weight beside it is in grams.
 const inKg = (p: Part) => p.by !== 'piecesEach' && rateUnits.g === 'kg', worth = (p: Part) => inKg(p) ? `${money(gramRatePaise('kg', p.paise, p.milli))}/kg` : moneyRate(p.paise, p.milli), each = (p: Part) => inKg(p) ? worth(p) : `${worth(p)}/${unit(p)}`;
 // A rate beside a figure it does not count on would read as times that figure, so it says itself what it counts on.
 const counted = has('piecesEach') || has('netEach') || has('weightEach');
 const rate = (p: Part) => has(p.by) ? units.size > 1 ? each(p) : worth(p) : counted ? `${count(p)}${p.by === 'piecesEach' ? ' pcs' : ''} × ${worth(p)}` : each(p);
 // What several rates count on stands line by line beside them.
 const figure = (l: Line, f: Part['by'], whole: string) => parts(l).some(p => p.by === f) ? parts(l).map(p => p.by === f ? `${has('name') && p.name ? `${p.name} ` : ''}${count(p)}` : '') : [whole];
 const columns = ([
  ['weightEach', 'Weight', l => figure(l, 'weightEach', weight(l.weightMg))], ['returnEach', 'Return', l => [weight(l.returnMg)]], ['diffEach', 'Difference', l => [weight(l.diffMg)]],
  ['piecesEach', 'Pieces', l => figure(l, 'piecesEach', l.pieces ? number(l.pieces) : '')], ['netEach', 'Net weight', l => figure(l, 'netEach', weight(l.netMg))], ['rate', counted ? '× Rate' : 'Rate', l => parts(l).map(rate)],
 ] as [SlipField, string, (l: Line) => string[]][]).filter(([f, , text]) => has(f) && lines.some(l => text(l).some(Boolean)));
 const all = addUp(lines.map(l => ({ ...l, title: '' })), false)[0];
 // The same in words. A weight or a count that has its rate beside it is not said twice, no figure is broken over two
 // lines, and no line begins with the dot.
 const words = (l: Line, total = false) => {
  const said = total ? [] : parts(l), left = (f: SlipField) => has(f) && !said.some(p => p.by === f);
  return [...said.map(p => has(p.by) ? `${has('name') && p.name ? `${p.name} ` : ''}${whole(`${count(p)}${p.by === 'piecesEach' ? ' pcs' : ''} × ${worth(p)}`)}` : whole(rate(p))),
   ...[left('netEach') && l.netMg ? `Net ${grams(l.netMg)}` : '', left('piecesEach') && l.pieces ? `${number(l.pieces)} pcs` : '', left('weightEach') && l.weightMg ? `Weight ${grams(l.weightMg)}` : '',
    has('returnEach') && l.returnMg ? `Return ${grams(l.returnMg)}` : '', has('diffEach') && l.diffMg ? `Difference ${grams(l.diffMg)}` : ''].map(whole)].filter(Boolean).join('\u00a0· ');
 };
 const small = (text: string, as = '') => text ? `<small${as}>${esc(text)}</small>` : '';
 // Without a name to stand under, the works need no column of their own until the figures come into it.
 const dated = has('date') && !added, named = added || has('template') || has('name') || has('number'), w = named || (has('sum') && !dated) ? 'w' : 'w nw';
 const tag = '<i>Unfinished</i>', beside = (amount: string) => amount ? `<span class="n t">${amount}</span>` : '', cell = (text: string[]) => `<td class="n f">${text.map(t => esc(t) || '&nbsp;').join('<br>')}</td>`;
 const row = (l: Line) => {
  const [first, ...rest] = [added || has('template') ? l.title : '', has('name') ? l.name : '', has('number') ? l.number : ''].filter(Boolean);
  const about = added ? [plural(l.works, 'work'), l.open ? `${l.open} unfinished` : ''].filter(Boolean).join(' · ') : '', open = !added && l.open;
  const amount = has('amount') ? `${open && !l.paise ? '' : esc(money(l.paise))}${open ? tag : ''}` : '';
  return `<tr>${dated ? `<td class="d">${esc(short ? dateLabel(l.date).replace(/ \d{4}$/, '') : dateLabel(l.date))}</td>` : ''}<td class="${w}">${beside(amount)}${first ? `<b>${esc(first)}</b>` : ''}${rest.map(t => ` · ${t === l.number ? `<span class="o">${esc(t)}</span>` : esc(t)}`).join('')}${open && !has('amount') ? tag : ''}${small(about)}${small(words(l), ' class="t"')}</td>${columns.map(([, , text]) => cell(text(l))).join('')}${has('amount') ? `<td class="n f">${amount}</td>` : ''}</tr>`;
 };
 const totals: Partial<Record<SlipField, string>> = all ? { weightEach: weight(all.weightMg), returnEach: weight(all.returnMg), diffEach: weight(all.diffMg), piecesEach: all.pieces ? number(all.pieces) : '', netEach: weight(all.netMg) } : {};
 const total = !has('sum') || !all ? '' : `<tfoot><tr>${dated ? '<td class="d">Total</td>' : ''}<td class="${w}">${beside(has('amount') ? esc(money(s.workPaise)) : '')}${dated ? '' : 'Total'}${small(words(all, true), ' class="t"')}</td>${columns.map(([f]) => cell([totals[f] ?? ''])).join('')}${has('amount') ? `<td class="n f">${esc(money(s.workPaise))}</td>` : ''}</tr></tfoot>`;
 return `<table class="${kind}"><thead><tr>${dated ? '<th>Date</th>' : ''}<th class="${w}"><div>${beside(has('amount') ? 'Amount' : '')}Work</div></th>${columns.map(([, label]) => `<th class="n f">${label}</th>`).join('')}${has('amount') ? `<th class="n f">${columns.at(-1)?.[0] === 'rate' ? '= ' : ''}Amount</th>` : ''}</tr></thead><tbody>${lines.map(row).join('') || '<tr><td colspan="9" class="none">No work in this period.</td></tr>'}</tbody>${total}</table>`;
}

function slipHTML(c: Company, { employee: e, statement: s, period }: Slip, { printer, each, fields }: SlipChoice) {
 const has = (f: SlipField) => fields.includes(f);
 const works = s.entries.filter(x => x.kind === 'work').map(lineOf);
 // The year of a date is left out where it is short of room, or where the top of the slip says it.
 const short = printer !== 'normal' || ((has('period') || has('printed')) && new Set(works.map(w => w.date.slice(0, 4))).size < 2);
 const due = -s.closingPaise;
 const who = [has('code') ? e.code : '', has('phone') ? e.phones[0] : ''].filter(Boolean).join(' · ');
 const when = [has('period') ? period : '', has('printed') ? `Printed ${dateLabel(today())}` : ''].filter(Boolean);
 const total = (key: 'pieces' | 'weightMg' | 'netMg') => s.templates.reduce((t, x) => t + (x[key] || 0), 0);
 const line = (name: string, value: string, big = false) => `<tr${big ? ' class="big"' : ''}><td class="w"><div>${esc(name)}</div></td><td class="n">${esc(value)}</td></tr>`;
 const totals = [
  has('opening') && s.openingPaise ? line('Balance before', side(s.openingPaise)) : '',
  has('pieces') && total('pieces') ? line('Total pieces', total('pieces').toLocaleString('en-IN')) : '',
  has('weight') && total('weightMg') ? line('Total weight', grams(total('weightMg'))) : '',
  has('net') && total('netMg') ? line('Total net weight', grams(total('netMg'))) : '',
  has('work') ? line(`Work · ${plural(s.works, 'work')}${s.open ? ` (${s.open} unfinished)` : ''}`, money(s.workPaise)) : '',
  has('paid') && s.paidPaise ? line(`Paid in this period · ${plural(s.wages, 'payment')}`, `− ${money(s.paidPaise)}`) : '',
  has('due') ? line(due < 0 ? 'Advance taken' : 'To pay', money(Math.abs(due)), true) : '',
 ].join('');
 // A label that cannot hold the list shows the works added up in its place (layLabels).
 const table = !has('works') ? '' : `${each ? worksTable('works', works, s, has, short) : ''}${!each || printer === 'label' ? worksTable('sum', addUp(works, has('rate')), s, has, short) : ''}`;
 const shop = [has('shop') ? `<b class="co">${esc(c.name)}</b>` : '', has('shopPhone') && c.phone ? esc(c.phone) : ''].filter(Boolean).join(' ');
 return `<section class="slip${each ? '' : ' compact'}">
${shop || has('title') ? `<header>${shop ? `<span>${shop}</span>` : ''}${has('title') ? '<h1>Work pay slip</h1>' : ''}</header>` : ''}
<div class="who"><b>${esc(e.name)}</b>${who ? `<span>${esc(who)}</span>` : ''}</div>${has('address') && e.address ? `<div class="when"><span>${esc(e.address)}</span></div>` : ''}
${when.length ? `<div class="when">${when.map(w => `<span>${esc(w)}</span>`).join('')}</div>` : ''}
${table}
${totals ? `<table class="tot"><tbody>${totals}</tbody></table>` : ''}
${has('sign') ? `<footer><span>Received by ${esc(e.name)}</span><span>For ${esc(c.name)}</span></footer>` : ''}
</section>`;
}

const common = `*{box-sizing:border-box;margin:0;padding:0}body{font-family:Inter,Arial,sans-serif;color:#000;-webkit-print-color-adjust:exact;print-color-adjust:exact}
.page{overflow:hidden;break-after:page;break-inside:avoid}.page:last-child{break-after:auto}
.slip{display:flex;flex-direction:column;gap:.5em;padding:3mm}
header{display:flex;justify-content:space-between;align-items:baseline;gap:0 2mm;flex-wrap:wrap;border-bottom:.3mm solid #000;padding-bottom:.25em}
.co{font-size:1.2em;overflow-wrap:anywhere}h1{font-size:.85em;text-transform:uppercase;letter-spacing:.06em}
.who,.when{display:flex;justify-content:space-between;align-items:baseline;gap:0 2mm;flex-wrap:wrap}.who b{font-size:1.2em;overflow-wrap:anywhere}.when{font-size:.85em}
/* A browser repeats the head and the foot of a table on every page it may run over, and leaves a page for that. These never run over one. */
thead,tfoot{display:table-row-group}
table{width:100%;border-collapse:collapse}th{font-size:.8em;text-align:left;vertical-align:bottom;border-bottom:.3mm solid #000;padding:.2em .3em}
td{padding:.25em;border-bottom:.15mm solid #999;vertical-align:top}td small{display:block;font-size:.84em;font-weight:400}
th:first-child,td:first-child{padding-left:0}th:last-child,td:last-child{padding-right:0}
.w{overflow-wrap:anywhere}.w>div{min-width:7em}th.w>div{min-width:9em}.n{text-align:right;white-space:nowrap}.d{white-space:nowrap}.none{text-align:center;padding:.8em}
i{font-style:normal;font-weight:400;font-size:.75em;border:.2mm solid #000;padding:0 .4em;margin-left:.5em;white-space:nowrap}
tfoot td{font-weight:700;border-bottom:0;border-top:.3mm solid #000}
.tot td{border:0;padding:.15em 0}.tot .big td{font-size:1.25em;font-weight:700;border-top:.3mm solid #000;padding-top:.25em}
footer{display:flex;justify-content:space-between;gap:4mm;margin-top:auto;padding-top:2.6em}footer span{flex:1;border-top:.2mm solid #000;padding-top:.25em;font-size:.78em;text-align:center;overflow-wrap:anywhere}
.o{white-space:nowrap}.t,.nw,.tight .f{display:none}.tight .t{display:block}.tight .nw{display:table-cell}.tight .n.t{float:right;padding-left:.6em}.tight th.w>div{min-width:15em}.nw small.t{font-size:1em}
.sum{display:none}.compact .works{display:none}.compact .sum{display:table}`;

/** How the slips came out: pages (or labels, or lengths of the roll), the most slips on one, and how many run over more than one place. */
export interface SlipFit { pages: number; most: number; long: number }
const mm = 96 / 25.4;
const tall = (s: HTMLElement) => s.getBoundingClientRect().height;
const listed = (s: HTMLElement) => s.querySelector<HTMLTableElement>(s.classList.contains('compact') ? 'table.sum' : 'table.works');

/** Gives each slip the shape that fits its width: a column for every figure, else the figures under the work's name. Answers those too wide
 * for either. */
function shape(slips: HTMLElement[]): Set<HTMLElement> {
 if (!slips.length) return new Set();
 const { paddingLeft, paddingRight } = getComputedStyle(slips[0]), edges = parseFloat(paddingLeft) + parseFloat(paddingRight);
 const wide = (list: HTMLElement[]) => list.filter(s => [...s.querySelectorAll('table')].some(t => t.offsetWidth > s.clientWidth - edges + 1));
 for (const s of slips) s.classList.remove('tight');
 const narrow = wide(slips);
 for (const s of narrow) s.classList.add('tight');
 return new Set(wide(narrow));
}
/** Sets the type of each slip as large as its place takes, and answers those too large for it even in the smallest. */
function shrink(slips: HTMLElement[], sizes: number[], height: number): HTMLElement[] {
 for (const pt of sizes) {
  if (!slips.length) break;
  for (const s of slips) s.style.fontSize = `${pt}pt`;
  const wide = shape(slips);
  slips = slips.filter(s => wide.has(s) || tall(s) > height);
 }
 return slips;
}
const sizesFrom = (from: number, to: number) => Array.from({ length: Math.max(1, Math.round((from - to) * 2) + 1) }, (_, i) => from - i / 2);

/** A slip longer than its place goes on in the next one: how many of its works each part takes, and how high the part is. Every part says
 * whose it is and which one, and the last has the totals. */
interface Parts { rows: number[]; heights: number[] }
function partsOf(s: HTMLElement, height: number): Parts {
 const table = listed(s), whole = tall(s);
 if (whole <= height || !table) return { rows: [], heights: [whole] };
 const box = s.getBoundingClientRect(), rows = [...table.tBodies[0].rows].map(r => r.getBoundingClientRect()), look = getComputedStyle(s), foot = parseFloat(look.paddingBottom);
 const name = s.querySelector('.who')!.getBoundingClientRect().height, last = rows[rows.length - 1];
 // The first part's name may take a second line for "1 of 3".
 const first = rows[0].top - box.top + name + foot, next = parseFloat(look.paddingTop) + name * 1.5 + parseFloat(look.rowGap) + table.tHead!.getBoundingClientRect().height + foot, end = box.bottom - last.bottom - foot;
 const p: Parts = { rows: [0], heights: [first] };
 const more = () => { p.rows.push(0); return p.heights.push(next) - 1; };
 let at = 0;
 for (const r of rows) {
  if (p.rows[at] && p.heights[at] + r.height > height) at = more();
  p.rows[at]++; p.heights[at] += r.height;
 }
 if (p.heights[at] + end > height) {
  // The totals take a work along, so they do not stand on a part of their own.
  const from = at; at = more();
  if (p.rows[from] > 1) { p.rows[from]--; p.heights[from] -= last.height; p.rows[at]++; p.heights[at] += last.height; }
 }
 p.heights[at] += end;
 return p;
}
function takeApart(s: HTMLElement, { rows }: Parts): HTMLElement[] {
 if (rows.length < 2) return [s];
 const page = s.ownerDocument, table = listed(s)!, body = [...table.tBodies[0].rows], after = [table.tFoot, ...s.querySelectorAll<HTMLElement>('.tot,footer')], name = s.querySelector('.who b')!;
 const out = rows.map((n, i) => {
  const mine = body.splice(0, n);
  if (!i) return s;
  const part = s.cloneNode(false) as HTMLElement, who = page.createElement('div'), list = table.cloneNode(false) as HTMLTableElement;
  who.className = 'who'; who.append(name.cloneNode(true));
  list.append(table.tHead!.cloneNode(true), page.createElement('tbody')); list.tBodies[0].append(...mine);
  part.append(who, list);
  return part;
 });
 const end = out[out.length - 1];
 for (const el of after) if (el) (el === table.tFoot ? listed(end)! : end).append(el);
 out.forEach((part, i) => part.querySelector('.who')!.append(Object.assign(page.createElement('span'), { textContent: `${i + 1} of ${out.length}` })));
 return out;
}

/** Lays the slips out on the pages of a normal printer, with dashed lines to cut along. */
function laySheets(page: Document, w: number, h: number, count: number): SlipFit {
 const bench = page.querySelector<HTMLElement>('.bench')!, all = [...bench.children] as HTMLElement[], W = w * mm, H = h * mm - 1;
 const add = (kind: string, to: HTMLElement) => { const el = page.createElement('div'); el.className = kind; to.append(el); return el; };
 let pages = 0, most = 0;
 const sheet = () => { pages++; return add('inner', add('page', page.body)); };
 if (count) {
  // Equal parts can lie in several ways: 6 are 2 across and 3 down, or 3 across and 2 down. The first slips try each, and the one that
  // lets them keep the largest type is taken; of two as good, the one with the wider slips.
  const sizes = sizesFrom(count === 1 ? 10 : 9.5, 6.5), ways = [1, 2, 3, 4, 5, 6].filter(n => count % n === 0).map(across => ({ across, wide: W / across, high: H / (count / across) }));
  const fair = ways.filter(x => x.wide >= 44 * mm && x.high >= 40 * mm), some = all.slice(0, 40);
  let way = fair[0] ?? ways[0], best = -1;
  if (fair.length > 1) for (const x of fair) {
   bench.style.width = `${x.wide}px`;
   const long = shrink(some, sizes, x.high), points = some.reduce((n, s) => n + (long.includes(s) ? 0 : parseFloat(s.style.fontSize)), 0);
   if (points > best) { best = points; way = x; }
  }
  const { across, wide, high } = way;
  bench.style.width = `${wide}px`;
  shrink(all, sizes, high);
  const plans = all.map(s => partsOf(s, high)), cells = all.flatMap((s, i) => takeApart(s, plans[i]));
  for (let i = 0; i < cells.length; i += count) {
   const grid = sheet(); grid.classList.add('grid');
   grid.style.gridTemplate = `repeat(${count / across}, minmax(0, 1fr)) / repeat(${across}, minmax(0, 1fr))`;
   cells.slice(i, i + count).forEach((s, n) => { if ((n + 1) % across) s.classList.add('cut-right'); if (n < count - across) s.classList.add('cut-below'); grid.append(s); });
  }
  bench.remove();
  return { pages, most: Math.min(count, cells.length), long: plans.filter(p => p.rows.length > 1).length };
 }
 // As many as fit: the page is cut into strips from top to bottom, as narrow as what the slips show allows, and each slip takes the first
 // place that is high enough for it. The figures stand in columns, or under the work's name when that saves a page, and so does type a
 // little smaller.
 interface Way { pt: number; tight: boolean; across: number; pages: number; plans: Parts[]; strips: { slip: number; part: number }[][] }
 let best: Way | undefined;
 for (const pt of [9, 8.5, 8]) for (const tight of [false, true]) {
  if (best?.pages === 1) break;
  bench.style.fontSize = `${pt}pt`;
  for (const s of all) s.classList.toggle('tight', tight);
  bench.style.width = '0';
  const least = Math.max(44 * mm, ...[...bench.querySelectorAll('table')].map(t => t.offsetWidth + 6 * mm + 1)), top = Math.min(5, Math.floor(W / least));
  if (!top && !tight) continue;
  for (let across = Math.max(1, Math.min(top, all.length)); across <= Math.max(1, top); across++) {
   bench.style.width = `${W / across}px`;
   const plans = all.map(s => partsOf(s, H)), strips: Way['strips'] = [], room: number[] = [];
   for (const [slip, { heights }] of plans.entries()) for (const [part, height] of heights.entries()) {
    // The parts of a long slip stand side by side, each in a strip that nothing is in yet.
    let at = heights.length > 1 ? -1 : room.findIndex(r => r >= height);
    if (at < 0) { at = room.push(H) - 1; strips.push([]); }
    strips[at].push({ slip, part }); room[at] -= height;
   }
   const pages = Math.ceil(strips.length / across);
   if (!best || pages < best.pages) best = { pt, tight, across, pages, plans, strips };
  }
 }
 const { pt, tight, across, plans, strips } = best!;
 for (const s of all) { s.classList.toggle('tight', tight); s.style.fontSize = `${pt}pt`; }
 const pieces = all.map((s, i) => takeApart(s, plans[i]));
 for (let i = 0; i < strips.length; i += across) {
  const inner = sheet(), here = strips.slice(i, i + across);
  for (const list of here) {
   const strip = add('strip', inner); strip.style.width = `${W / across}px`;
   for (const { slip, part } of list) { pieces[slip][part].classList.add('cut-below'); strip.append(pieces[slip][part]); }
  }
  most = Math.max(most, here.reduce((n, list) => n + list.length, 0));
 }
 bench.remove();
 return { pages, most, long: plans.filter(p => p.rows.length > 1).length };
}

/** Each slip its own page, as long as itself: the printer feeds and cuts no more paper than the slip needs. */
function layRoll(page: Document, roll: number): SlipFit {
 const all = [...page.querySelectorAll<HTMLElement>('.slip')];
 shape(all);
 const heights = all.map(s => Math.max(40, Math.ceil(tall(s) / mm) + 1));
 all.forEach((s, i) => { const p = page.createElement('div'); p.className = 'page'; p.style.setProperty('page', `slip${i}`); p.append(s); page.body.append(p); });
 page.querySelector('.bench')!.remove();
 const style = page.createElement('style');
 style.textContent = `@page{size:${roll}mm ${Math.max(40, ...heights)}mm;margin:0}${heights.map((h, i) => `@page slip${i}{size:${roll}mm ${h}mm;margin:0}`).join('')}`;
 page.head.append(style);
 return { pages: all.length, most: 1, long: 0 };
}

/** A label holds what fits: smaller type first, then the works added up by template, then smaller still; what is longer than that goes on on
 * the next label. */
function layLabels(page: Document, h: number, base: number): SlipFit {
 const all = [...page.querySelectorAll<HTMLElement>('.slip')], high = h * mm, sizes = sizesFrom(base, 6.5);
 let rest = shrink(all, sizes, high);
 for (const s of rest) if (s.querySelector('table.sum')) s.classList.add('compact');
 rest = shrink(shrink(rest, sizes, high), sizesFrom(Math.min(base, 6), 5), high);
 const plans = all.map(s => partsOf(s, high)), labels = all.flatMap((s, i) => takeApart(s, plans[i]));
 for (const s of labels) { const p = page.createElement('div'); p.className = 'page'; p.append(s); page.body.append(p); }
 page.querySelector('.bench')!.remove();
 return { pages: labels.length, most: 1, long: rest.length };
}

/** The slips as a page of HTML: its style, the slips one after another, and what lays them out once they can be measured, in the frame they
 * print from or in the one that shows them first. wide is the paper's width in millimetres; label is the label size (Settings →
 * Labels, pay slips). */
export function slipPages(c: Company, slips: Slip[], choice: SlipChoice, label: LabelSize): { style: string; body: string; wide: number; lay: (page: Document) => SlipFit } {
 const { printer, roll, count } = choice, body = `<div class="bench">${slips.map(s => slipHTML(c, s, choice)).join('')}</div>`;
 if (printer === 'normal') {
  const p = printOf(c), [a, b] = sheetOf(p), lies = landscapeOf(p), [w, h] = lies ? [b, a] : [a, b];
  // 5 mm that a printer may not reach, and 3 mm of each slip's own beside every cut.
  return { body, wide: w, lay: page => laySheets(page, w - 10, h - 10, count), style: `${common}@page{size:${p.pageSize === 'Custom' ? `${w}mm ${h}mm` : `${p.pageSize} ${lies ? 'landscape' : 'portrait'}`};margin:0}body{font-size:9pt}
.page{width:${w}mm;height:${h - 0.3}mm;padding:5mm}.inner{display:flex;height:100%}.grid{display:grid}.grid .slip{min-height:0;overflow:hidden}
.strip+.strip{border-left:.25mm dashed #777}.cut-below{border-bottom:.25mm dashed #777}.cut-right{border-right:.25mm dashed #777}
/* Measured as narrow as beside a cut line: a hair less can take one line more. */
.bench .slip{border:solid transparent;border-width:0 .25mm .25mm 0}` };
 }
 if (printer === 'thermal') {
  // What the printer reaches across the roll: 72 mm of an 80 mm roll, 48 mm of a 58 mm one.
  const reach = roll === 58 ? 48 : 72;
  return { body, wide: roll, lay: page => layRoll(page, roll), style: `${common}@page{size:${roll}mm 200mm;margin:0}body{font-size:${roll === 58 ? 7.4 : 8.6}pt;font-weight:500}
.bench,.page{width:${roll}mm}.slip{padding:3mm ${(roll - reach) / 2}mm 7mm}th,td small{font-weight:600}` };
 }
 const base = Math.round(Math.max(6, Math.min(10, Math.min(label.w, label.h) / 10)) * 2) / 2;
 return { body, wide: label.w, lay: page => layLabels(page, label.h, base), style: `${common}@page{size:${label.w}mm ${label.h}mm;margin:0}body{font-size:${base}pt}
.bench{width:${label.w}mm}.page{width:${label.w}mm;height:${label.h}mm}.slip{padding:${label.m}mm}.page .slip{height:100%}` };
}
/** Prints the slips on the printer chosen. */
export function printSlips(c: Company, slips: Slip[], choice: SlipChoice, label: LabelSize) {
 if (!slips.length) return;
 const { style, body, lay } = slipPages(c, slips, choice, label);
 printPage('Pay slips', style, body, page => { lay(page); });
}
