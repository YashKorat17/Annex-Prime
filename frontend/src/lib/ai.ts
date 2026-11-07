import { stockTotal, today, type Audit, type ERPRecord } from './types';
// AnnexPrime AI: stock demand prediction, smart reordering, sales forecasting, anomaly detection and customer
// intelligence, learned in this browser from the company's own bills of the metal the app works in. Nothing leaves
// the browser. Every model is a classic, explainable one, so each figure can be traced back to the bills:
//  - sales: damped Holt-Winters exponential smoothing on daily sales, with a weekly season and, once 13 months of bills
//    exist, festival and wedding months (each calendar month against the year); parameters picked by the smallest
//    one-step-ahead error, and checked on the last four weeks held back (accuracy);
//  - demand: Croston's method with the Syntetos-Boylan correction, made for items that sell now and then, per product;
//  - reordering: safety stock at a service level over the lead time, reorder point and order-up-to level;
//  - anomalies: robust z-scores (median and MAD) and rules: duplicates, stock checks and adjustments, rates, discounts,
//    cash over the legal limit, late and night entries, deleted bills;
//  - customers: RFM scores (recency, frequency, money) in fifths, segments, purchase gaps, churn risk, expected spend,
//    and product groups bought together (lift).
// Amounts are paise, weights milligrams, dates YYYY-MM-DD.

const DAY = 86400000;
const ms = (d: string) => Date.parse(d + 'T00:00:00Z');
const iso = (t: number) => new Date(t).toISOString().slice(0, 10);
export const addDays = (d: string, n: number) => iso(ms(d) + n * DAY);
export const daysBetween = (a: string, b: string) => Math.round((ms(b) - ms(a)) / DAY);
const sum = (xs: number[]) => xs.reduce((a, b) => a + b, 0);
const median = (xs: number[]) => { if (!xs.length) return 0; const s = [...xs].sort((a, b) => a - b), m = s.length >> 1; return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2; };
const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
// The robust z-score: how far a value is from the median, in MADs scaled to a normal spread.
const robustZ = (v: number, xs: number[]) => { const m = median(xs), mad = median(xs.map(x => Math.abs(x - m))) * 1.4826; return mad > 0 ? (v - m) / mad : 0; };
const digits = (s = '') => s.replace(/\D/g, '');
// Weekdays of a date, Monday first.
export const weekdays = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];
const weekdayOf = (d: string) => (new Date(ms(d)).getUTCDay() + 6) % 7;
// India's time, for when a bill was typed in.
const istHour = (at: string) => { const t = Date.parse(at); return Number.isNaN(t) ? -1 : new Date(t + 330 * 60000).getUTCHours(); };
const istDate = (at: string) => { const t = Date.parse(at); return Number.isNaN(t) ? '' : iso(t + 330 * 60000); };

// Sales count up, sales returns down; drafts moved nothing. The same reading as Statistics.
const saleSign: Record<string, number> = { sales: 1, retail: 1, sales_return: -1 };
export const signOf = (r: ERPRecord) => (r.kind === 'invoices' || r.kind === 'retail') && r.status !== 'draft' ? saleSign[r.type || 'sales'] ?? 0 : 0;
const weightOf = (r: ERPRecord) => sum(r.lines.map(l => l.netWeightMg || l.weightMg));
export type Measure = 'amount' | 'weight';
const valueOf = (r: ERPRecord, m: Measure) => signOf(r) * (m === 'amount' ? r.amountPaise : weightOf(r));

// ---------- Sales forecasting ----------

export interface Fit { level: number; trend: number; season: number[]; phi: number; sigma: number; alpha: number; beta: number; gamma: number }
export type Range = { value: number; low: number; high: number };

// One pass of damped additive Holt-Winters; sse counts one-step-ahead errors after the first two weeks.
function smooth(y: number[], m: number, seasonal: boolean, alpha: number, beta: number, gamma: number, phi: number) {
 const n = y.length, start = Math.min(n, 2 * m);
 let level = sum(y.slice(0, start)) / Math.max(1, start), trend = 0, sse = 0, count = 0;
 const season = Array<number>(m).fill(0);
 if (seasonal) {
  const cycles = Math.floor(Math.min(n, 4 * m) / m);
  for (let c = 0; c < cycles; c++) { const part = y.slice(c * m, c * m + m), mean = sum(part) / m; part.forEach((v, j) => season[j] += (v - mean) / cycles); }
 }
 for (let t = 0; t < n; t++) {
  const s = seasonal ? season[t % m] : 0, guess = level + phi * trend + s, err = y[t] - guess;
  if (t >= start) { sse += err * err; count++; }
  const next = alpha * (y[t] - s) + (1 - alpha) * (level + phi * trend);
  trend = beta * (next - level) + (1 - beta) * phi * trend;
  if (seasonal) season[t % m] = gamma * (y[t] - next) + (1 - gamma) * s;
  level = next;
 }
 return { sse, fit: { level, trend, season: seasonal ? season : [], phi, sigma: Math.sqrt(sse / Math.max(1, count)), alpha, beta, gamma } as Fit };
}

// Picks the smoothing that best foretold each next day of the series. A season needs four full weeks.
export function holtWinters(y: number[], m = 7): Fit {
 const seasonal = y.length >= 4 * m;
 let best: Fit | null = null, least = Infinity;
 for (const alpha of [0.05, 0.1, 0.2, 0.35, 0.5]) for (const beta of [0, 0.02, 0.08]) for (const gamma of seasonal ? [0.05, 0.15, 0.3] : [0]) for (const phi of [0.9, 0.98]) {
  const r = smooth(y, m, seasonal, alpha, beta, gamma, phi);
  if (r.sse < least) { least = r.sse; best = r.fit; }
 }
 return best!;
}

// h days after the series ends (h = 1 is the next day).
const ahead = (f: Fit, n: number, h: number) => { let t = 0, p = 1; for (let i = 1; i <= h; i++) { p *= f.phi; t += p; } return f.level + t * f.trend + (f.season.length ? f.season[(n + h - 1) % f.season.length] : 0); };

// Festival and wedding months: each calendar month's average day against the whole series', from 13+ months of days.
// A month seen on few days leans back towards 1, and no month goes beyond a fifth or five times the average.
export function monthFactors(days: string[], y: number[]): number[] | null {
 if (y.length < 395) return null;
 const total = Array<number>(12).fill(0), count = Array<number>(12).fill(0);
 days.forEach((d, i) => { const mo = Number(d.slice(5, 7)) - 1; total[mo] += y[i]; count[mo]++; });
 const avg = sum(y) / y.length;
 if (avg <= 0) return null;
 return total.map((t, i) => { if (!count[i]) return 1; const raw = clamp(t / count[i] / avg, 0.2, 5); return 1 + (raw - 1) * Math.min(1, count[i] / 60); });
}
const factorOn = (f: number[] | null, d: string) => f ? f[Number(d.slice(5, 7)) - 1] : 1;

export interface SalesForecast {
 ready: boolean; method: string; festival: boolean; days: { date: string; value: number; low: number; high: number }[]; history: { date: string; value: number }[];
 next7: Range; next30: Range; next90: Range; last30: number; change: number | null; accuracy: number | null; weekday: number[]; factors: number[] | null;
 months: { month: string; actual?: number; forecast?: number; low?: number; high?: number }[];
}
// 80% of real days fall inside the range: ±1.28 standard errors, which grow with the days added up.
const Z80 = 1.2816;

// Daily sales (amount with tax, or net weight) up to yesterday, from the first bill but no more than two years back.
export function dailySales(records: ERPRecord[], measure: Measure, end = addDays(today(), -1)) {
 const byDay = new Map<string, number>();
 let first = '';
 for (const r of records) { if (!signOf(r) || !r.date || r.date > end) continue; byDay.set(r.date, (byDay.get(r.date) ?? 0) + valueOf(r, measure)); if (!first || r.date < first) first = r.date; }
 const days: string[] = [], y: number[] = [];
 if (!first) return { days, y };
 const from = first < addDays(end, -729) ? addDays(end, -729) : first;
 for (let d = from; d <= end; d = addDays(d, 1)) { days.push(d); y.push(byDay.get(d) ?? 0); }
 return { days, y };
}

export function forecastSales(records: ERPRecord[], measure: Measure, months = 3): SalesForecast {
 const day = today(), thisMonth = day.slice(0, 7);
 const { days, y } = dailySales(records, measure);
 const empty: Range = { value: 0, low: 0, high: 0 };
 const monthOf = (k: number) => { const [yy, mm] = thisMonth.split('-').map(Number); return new Date(Date.UTC(yy, mm - 1 + k, 1)).toISOString().slice(0, 7); };
 const pastMonths = Array.from({ length: 12 }, (_, i) => monthOf(i - 12));
 const actualBy = new Map<string, number>();
 days.forEach((d, i) => actualBy.set(d.slice(0, 7), (actualBy.get(d.slice(0, 7)) ?? 0) + y[i]));
 // Today so far counts in this month's actual sales.
 const todaySoFar = sum(records.filter(r => r.date === day).map(r => valueOf(r, measure)));
 actualBy.set(thisMonth, (actualBy.get(thisMonth) ?? 0) + todaySoFar);
 const history = days.map((date, i) => ({ date, value: y[i] }));
 const weekday = Array<number>(7).fill(0), seen = Array<number>(7).fill(0);
 days.slice(-182).forEach((d, i, list) => { const k = weekdayOf(d); weekday[k] += y[y.length - list.length + i]; seen[k]++; });
 const perWeekday = weekday.map((t, i) => seen[i] ? t / seen[i] : 0);
 if (days.length < 14 || !y.some(v => v)) return { ready: false, method: '', festival: false, days: [], history, next7: empty, next30: empty, next90: empty, last30: sum(y.slice(-30)), change: null, accuracy: null, weekday: perWeekday, factors: null, months: pastMonths.map(month => ({ month, actual: actualBy.get(month) ?? 0 })) };
 const factors = monthFactors(days, y);
 const plain = y.map((v, i) => v / factorOn(factors, days[i]));
 const fit = holtWinters(plain);
 // To the end of the third month ahead.
 const lastDay = iso(Date.UTC(Number(monthOf(months + 1).slice(0, 4)), Number(monthOf(months + 1).slice(5, 7)) - 1, 1) - DAY);
 const horizon = daysBetween(day, lastDay) + 1;
 const out: SalesForecast['days'] = [];
 for (let h = 1; h <= horizon; h++) {
  const date = addDays(day, h - 1), f = factorOn(factors, date), value = Math.max(0, ahead(fit, plain.length, h) * f), spread = Z80 * fit.sigma * f;
  out.push({ date, value, low: Math.max(0, value - spread), high: value + spread });
 }
 const total = (n: number): Range => { const part = out.slice(0, n), value = sum(part.map(p => p.value)), spread = Z80 * fit.sigma * Math.sqrt(n) * (sum(part.map(p => factorOn(factors, p.date))) / Math.max(1, part.length)); return { value, low: Math.max(0, value - spread), high: value + spread }; };
 // Held back: the model fitted without the last 28 days, against what they really sold.
 let accuracy: number | null = null;
 if (plain.length >= 90) {
  const back = holtWinters(plain.slice(0, -28)), n = plain.length - 28;
  const guess = sum(Array.from({ length: 28 }, (_, i) => Math.max(0, ahead(back, n, i + 1)) * factorOn(factors, days[n + i]))), real = sum(y.slice(-28));
  if (real > 0) accuracy = clamp(1 - Math.abs(guess - real) / real, 0, 1);
 }
 const last30 = sum(y.slice(-30)), next30 = total(30);
 const forecastBy = new Map<string, Range>();
 for (const p of out) { const k = p.date.slice(0, 7), r = forecastBy.get(k) ?? { value: 0, low: 0, high: 0 }; r.value += p.value; forecastBy.set(k, r); }
 const chart = [...pastMonths, ...Array.from({ length: months + 1 }, (_, i) => monthOf(i))].map(month => {
  const actual = month <= thisMonth ? actualBy.get(month) ?? 0 : undefined, f = forecastBy.get(month);
  if (!f) return { month, actual };
  // This month: what is sold so far and the forecast for the rest of it.
  const n = out.filter(p => p.date.startsWith(month)).length, spread = Z80 * fit.sigma * Math.sqrt(n) * (factors ? factors[Number(month.slice(5, 7)) - 1] : 1);
  const value = (actual ?? 0) + f.value;
  return { month, actual, forecast: value, low: Math.max(actual ?? 0, value - spread), high: value + spread };
 });
 return {
  ready: true, festival: !!factors, factors, days: out, history, next7: total(7), next30, next90: total(90), last30, change: last30 > 0 ? (next30.value - last30) / last30 : null, accuracy, weekday: perWeekday, months: chart,
  method: `Holt-Winters, level ${fit.alpha}, trend ${fit.beta}, damped ${fit.phi}${fit.season.length ? `, weekly season ${fit.gamma}` : ''}${factors ? ', festival months' : ''}`,
 };
}

// ---------- Stock demand prediction ----------

export type Trend = 'rising' | 'falling' | 'steady' | 'new' | '';
export interface Demand { product: ERPRecord; perDay: number; next30: number; prob7: number; prob30: number; nextIn: number | null; since: number | null; lastSold: string; sales: number; trend: Trend; stock: number; cover: number; sigma: number }

// Croston's method (Syntetos-Boylan): the size of a sale and the days between sales are smoothed apart, so a piece that
// sells every few weeks gets a steady daily rate instead of a run of zeros and spikes.
function croston(y: number[], alpha = 0.15) {
 let size = 0, interval = 0, gap = 1, any = false;
 for (const v of y) {
  if (v > 0) { if (!any) { size = v; interval = gap; any = true; } else { size += alpha * (v - size); interval += alpha * (gap - interval); } gap = 1; }
  else gap++;
 }
 return any ? { rate: (1 - alpha / 2) * size / Math.max(1, interval), interval: Math.max(1, interval), since: gap - 1 } : null;
}

// Each product's net weight sold a day over the last year (returns taken off), and what that says of the next month.
// season is how much busier the next 30 days usually are than the average day (festival months), 1 without a year of bills.
export function predictDemand(records: ERPRecord[], season = 1): Demand[] {
 const day = today(), from = addDays(day, -364);
 const sold = new Map<string, number[]>(), count = new Map<string, number>(), last = new Map<string, string>();
 for (const r of records) {
  const s = signOf(r);
  if (!s || r.date < from || r.date > day) continue;
  const i = daysBetween(from, r.date);
  for (const l of r.lines) {
   if (!l.productId) continue;
   const row = sold.get(l.productId) ?? Array<number>(365).fill(0);
   row[i] += s * (l.netWeightMg || l.weightMg);
   sold.set(l.productId, row);
   if (s > 0) { count.set(l.productId, (count.get(l.productId) ?? 0) + 1); if ((last.get(l.productId) ?? '') < r.date) last.set(l.productId, r.date); }
  }
 }
 return records.filter(r => r.kind === 'products').map(p => {
  const y = (sold.get(p.id) ?? Array<number>(365).fill(0)).map(v => Math.max(0, v)), stock = stockTotal(p);
  const c = croston(y);
  if (!c) return { product: p, perDay: 0, next30: 0, prob7: 0, prob30: 0, nextIn: null, since: null, lastSold: '', sales: 0, trend: '' as Trend, stock, cover: Infinity, sigma: 0 };
  // Demand that stopped long ago fades: past twice its usual gap, the rate shrinks by the gaps it overstays.
  const alive = c.since <= 2 * c.interval ? 1 : Math.exp(-(c.since - 2 * c.interval) / c.interval);
  const perDay = c.rate * alive * season, events = alive / c.interval;
  const recent = sum(y.slice(-30)) / 30, before = sum(y.slice(-120, -30)) / 90, sales = count.get(p.id) ?? 0;
  const trend: Trend = sales < 3 ? '' : before === 0 ? (recent > 0 ? 'new' : '') : recent / before > 1.3 ? 'rising' : recent / before < 0.7 ? 'falling' : 'steady';
  const last90 = y.slice(-90), mean = sum(last90) / 90, sigma = Math.sqrt(sum(last90.map(v => (v - mean) ** 2)) / 89);
  return { product: p, perDay, next30: perDay * 30, prob7: 1 - Math.exp(-events * 7), prob30: 1 - Math.exp(-events * 30), nextIn: alive < 0.05 ? null : Math.max(0, Math.round(c.interval - c.since)), since: c.since, lastSold: last.get(p.id) ?? '', sales, trend, stock, cover: perDay > 0 ? stock / perDay : Infinity, sigma };
 });
}

// The next 30 days' festival factor against the average month (1 without 13 months of bills).
export const seasonAhead = (f: number[] | null) => { if (!f) return 1; const day = today(); return sum(Array.from({ length: 30 }, (_, i) => factorOn(f, addDays(day, i)))) / 30; };

// Demand by product group: what each group is expected to sell in the next 30 days.
export function groupDemand(list: Demand[]) {
 const by = new Map<string, { group: string; next30: number; stock: number; products: number; rising: number }>();
 for (const d of list) { if (!d.perDay) continue; const g = d.product.group || 'No group', row = by.get(g) ?? { group: g, next30: 0, stock: 0, products: 0, rising: 0 }; row.next30 += d.next30; row.stock += d.stock; row.products++; if (d.trend === 'rising' || d.trend === 'new') row.rising++; by.set(g, row); }
 return [...by.values()].sort((a, b) => b.next30 - a.next30);
}

// ---------- Smart reordering ----------

export interface ReorderOptions { lead: number; cover: number; service: number }
export const serviceZ: Record<number, number> = { 90: 1.2816, 95: 1.6449, 99: 2.3263 };
export interface Reorder { d: Demand; committed: number; position: number; safety: number; point: number; upTo: number; qty: number; urgency: 'now' | 'soon' | 'ok' | 'over'; supplier?: { id: string; name: string; date: string; touchBps: number } }

// Stock to hold: enough for the days until new stock arrives (lead) plus a safety margin for a busier spell, at the chosen
// service level; once stock less open orders falls to that (the reorder point), order up to lead + cover days of demand.
// Open customer orders already promise stock away. Quantities round up to whole grams.
export function reorderPlan(records: ERPRecord[], demand: Demand[], o: ReorderOptions): Reorder[] {
 const z = serviceZ[o.service] ?? 1.6449;
 const committed = new Map<string, number>();
 for (const r of records) if (r.kind === 'orders' && ['open', 'in_progress', 'ready'].includes(r.status) && !r.convertedId) for (const l of r.lines) if (l.productId) committed.set(l.productId, (committed.get(l.productId) ?? 0) + (l.netWeightMg || l.weightMg));
 const supplier = new Map<string, Reorder['supplier']>();
 for (const r of records) if (r.kind === 'invoices' && r.type === 'purchase' && r.status !== 'draft') for (const l of r.lines) { const s = supplier.get(l.productId); if (l.productId && (!s || s.date < r.date)) supplier.set(l.productId, { id: r.customerId, name: r.customerName, date: r.date, touchBps: l.touchBps }); }
 return demand.filter(d => d.perDay > 0 || committed.has(d.product.id)).map(d => {
  const held = committed.get(d.product.id) ?? 0, position = d.stock - held;
  const safety = z * d.sigma * Math.sqrt(o.lead), point = d.perDay * o.lead + safety, upTo = d.perDay * (o.lead + o.cover) + safety;
  const qty = position <= point ? Math.ceil(Math.max(0, upTo - position) / 1000) * 1000 : 0;
  const urgency: Reorder['urgency'] = qty && (position <= safety || position <= d.perDay * o.lead) ? 'now' : qty ? 'soon' : d.perDay > 0 && d.stock > d.perDay * 180 ? 'over' : 'ok';
  return { d, committed: held, position, safety, point, upTo, qty, urgency, supplier: supplier.get(d.product.id) };
 }).sort((a, b) => ({ now: 0, soon: 1, over: 3, ok: 2 })[a.urgency] - ({ now: 0, soon: 1, over: 3, ok: 2 })[b.urgency] || a.d.cover - b.d.cover);
}

// ---------- Anomaly detection ----------

export type AnomalyKind = 'duplicate' | 'stock' | 'suspicious';
export interface Anomaly { id: string; kind: AnomalyKind; level: 'high' | 'medium' | 'low'; title: string; detail: string; href?: string; date: string }
// Income Tax Act section 269ST: no one may take ₹2,00,000 or more in cash from one person in one day.
export const cashLimit = 200000_00;
const billHref = (r: ERPRecord) => `/${r.kind === 'retail' ? 'retail' : r.kind === 'payments' ? 'payments' : 'invoices'}/${r.id}`;
const partyOf = (r: ERPRecord) => r.customerId ? `c:${r.customerId}` : digits(r.phones?.[0]) ? `p:${digits(r.phones[0])}` : r.name ? `n:${r.name.trim().toLowerCase()}` : '';
const partyName = (r: ERPRecord) => r.customerName || r.name || 'Walk-in buyer';
const linesKey = (r: ERPRecord) => r.lines.map(l => `${l.productId}:${l.netWeightMg}:${l.amountPaise}`).sort().join('|');

// money and grams format figures for the words; they come from the page so weights keep the company's decimals.
export function detectAnomalies(records: ERPRecord[], audit: Audit[], fmt: { money: (p: number) => string; grams: (mg: number) => string }): Anomaly[] {
 const out: Anomaly[] = [];
 const bills = records.filter(r => (r.kind === 'invoices' || r.kind === 'retail') && r.status !== 'draft');
 // Duplicates: the same kind of bill to the same party for the same amount, with the same lines, within 3 days.
 const groups = new Map<string, ERPRecord[]>();
 for (const r of bills) { const p = partyOf(r); if (!p || !r.amountPaise) continue; const k = `${r.kind}|${r.type}|${p}|${r.amountPaise}`; groups.set(k, [...(groups.get(k) ?? []), r]); }
 for (const list of groups.values()) {
  if (list.length < 2) continue;
  list.sort((a, b) => a.date.localeCompare(b.date));
  for (let i = 1; i < list.length; i++) {
   const a = list[i - 1], b = list[i], apart = daysBetween(a.date, b.date), same = linesKey(a) === linesKey(b);
   if (apart > 3 || (!same && apart > 0)) continue;
   out.push({ id: `dup:${a.id}:${b.id}`, kind: 'duplicate', level: same && !apart ? 'high' : same ? 'medium' : 'low', date: b.date, href: billHref(b),
    title: `${b.code} may repeat ${a.code}`, detail: `${partyName(b)}, ${fmt.money(b.amountPaise)}${same ? ', the same lines' : ', different lines'}, ${apart ? `${apart} day${apart === 1 ? '' : 's'} apart` : 'the same day'}.` });
  }
 }
 const pays = records.filter(r => r.kind === 'payments');
 const payGroups = new Map<string, ERPRecord[]>();
 for (const r of pays) { if (!r.customerId || !r.amountPaise) continue; const k = `${r.customerId}|${r.direction}|${r.amountPaise}|${r.fineMg}|${r.date}`; payGroups.set(k, [...(payGroups.get(k) ?? []), r]); }
 for (const list of payGroups.values()) for (let i = 1; i < list.length; i++) out.push({ id: `dup:${list[i - 1].id}:${list[i].id}`, kind: 'duplicate', level: 'medium', date: list[i].date, href: billHref(list[i]), title: `Payment ${list[i].code} may repeat ${list[i - 1].code}`, detail: `${partyName(list[i])}, ${fmt.money(list[i].amountPaise)} ${list[i].direction === 'paid' ? 'paid' : 'received'} twice the same day.` });

 // Stock: metal stock checks far from the books, and stock adjustments far bigger than usual.
 const checks = records.filter(r => r.kind === 'commodities' && r.direction === 'check' && r.bookMg > 0);
 for (const r of checks) {
  const diff = r.weightMg - r.bookMg, share = Math.abs(diff) / r.bookMg;
  if (Math.abs(diff) < 1000 && share < 0.001) continue;
  out.push({ id: `chk:${r.id}`, kind: 'stock', level: share >= 0.005 || Math.abs(diff) >= 50000 ? 'high' : 'medium', date: r.date, href: `/metal-stock/${r.id}`,
   title: `Stock check ${diff < 0 ? 'short' : 'over'} by ${fmt.grams(Math.abs(diff))}`, detail: `Weighed ${fmt.grams(r.weightMg)} against ${fmt.grams(r.bookMg)} in the books (${(share * 100).toFixed(2)}%).` });
 }
 const moves = audit.filter(a => a.action === 'adjusted stock').map(a => ({ a, g: Number(/([+-]\d+(?:\.\d+)?) g/.exec(a.detail)?.[1] ?? NaN) })).filter(m => !Number.isNaN(m.g));
 const sizes = moves.map(m => Math.abs(m.g)), perDay = new Map<string, number>();
 for (const m of moves) { const k = `${m.a.actorId || m.a.actor}|${istDate(m.a.at)}`; perDay.set(k, (perDay.get(k) ?? 0) + 1); }
 for (const m of moves) {
  const z = sizes.length >= 8 ? robustZ(Math.abs(m.g), sizes) : 0, night = istHour(m.a.at), late = night >= 22 || (night >= 0 && night < 6);
  const many = (perDay.get(`${m.a.actorId || m.a.actor}|${istDate(m.a.at)}`) ?? 0) >= 10;
  if (z < 3.5 && !late && !many) continue;
  out.push({ id: `adj:${m.a.id}`, kind: 'stock', level: z >= 3.5 && m.g < 0 ? 'high' : z >= 3.5 ? 'medium' : 'low', date: istDate(m.a.at), href: m.a.recordId ? `/products/${m.a.recordId}` : undefined,
   title: z >= 3.5 ? `Unusually ${m.g < 0 ? 'large stock removal' : 'large stock addition'}` : late ? 'Stock changed at night' : 'Many stock changes in one day',
   detail: `${m.a.detail} by ${m.a.actor}${late ? `, at ${new Date(m.a.at).toLocaleTimeString('en-IN', { hour: '2-digit', minute: '2-digit', timeZone: 'Asia/Kolkata' })}` : ''}${many ? `, one of ${perDay.get(`${m.a.actorId || m.a.actor}|${istDate(m.a.at)}`)} that day` : ''}.` });
 }

 // Suspicious: a bill far bigger than the customer usually buys.
 const sales = bills.filter(r => signOf(r) > 0 && r.amountPaise > 0), byParty = new Map<string, ERPRecord[]>();
 for (const r of sales) { const p = partyOf(r); if (p) byParty.set(p, [...(byParty.get(p) ?? []), r]); }
 for (const list of byParty.values()) {
  if (list.length < 5) continue;
  const logs = list.map(r => Math.log(r.amountPaise));
  for (const r of list) { const z = robustZ(Math.log(r.amountPaise), logs); if (z >= 3.5) out.push({ id: `big:${r.id}`, kind: 'suspicious', level: z >= 5 ? 'medium' : 'low', date: r.date, href: billHref(r), title: `${r.code} is far above ${partyName(r)}'s usual bill`, detail: `${fmt.money(r.amountPaise)} against a usual ${fmt.money(Math.round(Math.exp(median(logs))))}.` }); }
 }
 // The metal rate on retail bills is the day's rate: one far from the other bills' that week is a typing slip or a favour.
 const rated = bills.flatMap(r => r.lines.filter(l => l.rateType === 'retail' && (l.fineRatePaise ?? 0) > 0).map(l => ({ r, l })));
 const ratesOn = new Map<string, number[]>();
 for (const { r, l } of rated) { const k = `${l.metal}|${r.date}`; ratesOn.set(k, [...(ratesOn.get(k) ?? []), l.fineRatePaise!]); }
 for (const { r, l } of rated) {
  const near = Array.from({ length: 7 }, (_, i) => ratesOn.get(`${l.metal}|${addDays(r.date, i - 3)}`) ?? []).flat();
  if (near.length < 4) continue;
  const usual = median(near), off = (l.fineRatePaise! - usual) / usual;
  if (Math.abs(off) < 0.05) continue;
  out.push({ id: `rate:${r.id}:${l.productId}:${l.fineRatePaise}`, kind: 'suspicious', level: Math.abs(off) >= 0.1 ? 'high' : 'medium', date: r.date, href: billHref(r), title: `Metal rate ${off < 0 ? 'below' : 'above'} the day's on ${r.code}`, detail: `${l.description || 'A line'} at ${fmt.money(l.fineRatePaise!)} a gram; bills of those days used about ${fmt.money(Math.round(usual))} (${(off * 100).toFixed(1)}%).` });
 }
 // Large discounts on retail bills.
 for (const r of bills) {
  const before = r.amountPaise + (r.discountPaise || 0), share = before > 0 ? (r.discountPaise || 0) / before : 0;
  if (share >= 0.1) out.push({ id: `disc:${r.id}`, kind: 'suspicious', level: share >= 0.2 ? 'high' : 'medium', date: r.date, href: billHref(r), title: `Discount of ${(share * 100).toFixed(1)}% on ${r.code}`, detail: `${fmt.money(r.discountPaise)} off ${fmt.money(before)} for ${partyName(r)}.` });
 }
 // Cash from one person in one day at or over the legal limit, across payments and retail bills.
 const cash = new Map<string, { total: number; name: string; date: string; href: string }>();
 const addCash = (party: string, name: string, date: string, paise: number, href: string) => { if (!party || paise <= 0) return; const k = `${party}|${date}`, c = cash.get(k) ?? { total: 0, name, date, href }; c.total += paise; cash.set(k, c); };
 for (const r of pays) if (r.direction !== 'paid') addCash(partyOf(r), partyName(r), r.date, sum((r.parts ?? []).filter(p => p.mode === 'cash').map(p => p.amountPaise)), billHref(r));
 for (const r of bills) for (const p of r.pays ?? []) addCash(partyOf(r), partyName(r), p.date || r.date, sum(p.parts.filter(x => x.mode === 'cash').map(x => x.amountPaise)) - (p.returnPaise || 0), billHref(r));
 for (const [k, c] of cash) if (c.total >= cashLimit) out.push({ id: `cash:${k}`, kind: 'suspicious', level: 'high', date: c.date, href: c.href, title: `${fmt.money(c.total)} cash from ${c.name} in one day`, detail: 'At or over ₹2,00,000 in cash from one person in a day, which section 269ST of the Income Tax Act does not allow.' });
 // Bills typed in long after their date, or at night.
 for (const r of bills) {
  const typed = istDate(r.createdAt), late = typed && r.date ? daysBetween(r.date, typed) : 0, hour = istHour(r.createdAt);
  if (late > 7) out.push({ id: `late:${r.id}`, kind: 'suspicious', level: late > 30 ? 'medium' : 'low', date: r.date, href: billHref(r), title: `${r.code} entered ${late} days after its date`, detail: `Dated ${r.date}, typed in on ${typed}. Back-dated bills change books already closed.` });
  else if (hour >= 23 || (hour >= 0 && hour < 5)) out.push({ id: `night:${r.id}`, kind: 'suspicious', level: 'low', date: r.date, href: billHref(r), title: `${r.code} entered at night`, detail: `Typed in at ${new Date(r.createdAt).toLocaleTimeString('en-IN', { hour: '2-digit', minute: '2-digit', timeZone: 'Asia/Kolkata' })}, outside shop hours.` });
 }
 // Deleted bills and payments (the activity log, which owners and administrators read).
 for (const a of audit) if (['deleted invoices', 'deleted retail', 'deleted payments'].includes(a.action)) out.push({ id: `del:${a.id}`, kind: 'suspicious', level: 'medium', date: istDate(a.at), title: `${a.detail.split(' · ')[0] || 'A record'} was deleted`, detail: `${a.action[8].toUpperCase()}${a.action.slice(9)} deleted by ${a.actor}. Deleted bills leave a gap in the numbers.` });
 const rank = { high: 0, medium: 1, low: 2 };
 return out.sort((a, b) => rank[a.level] - rank[b.level] || b.date.localeCompare(a.date));
}

// ---------- Customer intelligence ----------

export type Segment = 'champions' | 'loyal' | 'promising' | 'new' | 'attention' | 'atRisk' | 'cantLose' | 'hibernating' | 'oneTime' | 'lost';
export const segments: Record<Segment, { label: string; about: string; act: string }> = {
 champions: { label: 'Champions', about: 'Buy often, lately, and spend the most', act: 'Show them new designs first' },
 loyal: { label: 'Loyal', about: 'Buy regularly', act: 'Thank them; suggest matching pieces' },
 promising: { label: 'Promising', about: 'Bought lately, a few times', act: 'Invite them back with what they like' },
 new: { label: 'New', about: 'First purchase lately', act: 'Welcome them; ask how they liked it' },
 attention: { label: 'Need attention', about: 'Buying less often than before', act: 'Call before they drift away' },
 atRisk: { label: 'At risk', about: 'Bought often, not lately', act: 'Reach out with an offer' },
 cantLose: { label: "Can't lose them", about: 'Big buyers gone quiet', act: 'Call them yourself' },
 hibernating: { label: 'Hibernating', about: 'Few, small purchases, long ago', act: 'Festival offers only' },
 oneTime: { label: 'One-time', about: 'Bought once, a while ago', act: 'A reminder at the next festival' },
 lost: { label: 'Lost', about: 'Bought once, long ago', act: 'Leave unless they come back' },
};
export interface CustomerInsight { key: string; id?: string; name: string; phone: string; href?: string; visits: number; spend: number; weight: number; first: string; last: string; recency: number; gap: number | null; nextDate: string | null; due: 'overdue' | 'soon' | ''; churn: number; segment: Segment; r: number; f: number; m: number; value12: number; groups: string[]; avgBill: number; weekday: string }
export interface Pair { a: string; b: string; bills: number; lift: number; confidence: number }

// Scores 1–5 by fifths of the list (5 the best); higher is better unless low is.
function fifths(values: number[], low = false) { const sorted = [...values].sort((a, b) => a - b); return (v: number) => { if (sorted.length < 5) return 3; const below = sorted.filter(x => x < v).length / sorted.length; const s = Math.min(5, 1 + Math.floor(below * 5)); return low ? 6 - s : s; }; }

function segmentOf(r: number, f: number, m: number, visits: number): Segment {
 if (visits === 1) return r >= 4 ? 'new' : r >= 2 ? 'oneTime' : 'lost';
 if (r >= 4 && f >= 4 && m >= 4) return 'champions';
 if (r <= 2 && f >= 4 && m >= 4) return 'cantLose';
 if (r <= 2 && f >= 3) return 'atRisk';
 if (f >= 4 || (f >= 3 && r >= 3)) return 'loyal';
 if (r >= 4) return 'promising';
 if (r === 3) return 'attention';
 return 'hibernating';
}

// Who buys, how often and what: a customer of an invoice is their account; a retail buyer is known by phone (or name).
// A visit is a day with a purchase. Returns take money off, not visits.
export function customerInsights(records: ERPRecord[]) {
 const day = today(), yearAgo = addDays(day, -365), byId = new Map(records.map(r => [r.id, r]));
 type Acc = { key: string; id?: string; name: string; phone: string; dates: Set<string>; spend: number; spendYear: number; visitsYear: Set<string>; weight: number; bills: number; billed: number; groups: Map<string, number>; days: number[] };
 const acc = new Map<string, Acc>();
 const baskets: Set<string>[] = [];
 for (const r of records) {
  const s = signOf(r), key = partyOf(r);
  if (!s || !key) continue;
  const c = byId.get(r.customerId);
  const a = acc.get(key) ?? { key, id: r.customerId || undefined, name: c?.name || partyName(r), phone: c?.phones?.[0] || r.phones?.[0] || '', dates: new Set(), spend: 0, spendYear: 0, visitsYear: new Set(), weight: 0, bills: 0, billed: 0, groups: new Map(), days: Array<number>(7).fill(0) };
  a.spend += s * r.amountPaise; a.weight += s * weightOf(r);
  if (r.date >= yearAgo) a.spendYear += s * r.amountPaise;
  if (s > 0) {
   if (!a.dates.has(r.date)) a.days[weekdayOf(r.date)]++;
   a.dates.add(r.date); a.bills++; a.billed += r.amountPaise;
   if (r.date >= yearAgo) a.visitsYear.add(r.date);
   const basket = new Set<string>();
   for (const l of r.lines) { const g = byId.get(l.productId)?.group; if (g) { a.groups.set(g, (a.groups.get(g) ?? 0) + (l.netWeightMg || l.weightMg)); basket.add(g); } }
   if (basket.size) baskets.push(basket);
  }
  acc.set(key, a);
 }
 const rows = [...acc.values()].filter(a => a.dates.size);
 const recencyOf = (a: Acc) => daysBetween([...a.dates].sort().at(-1)!, day);
 const rScore = fifths(rows.map(recencyOf), true), fScore = fifths(rows.map(a => a.visitsYear.size)), mScore = fifths(rows.map(a => a.spendYear));
 const list: CustomerInsight[] = rows.map(a => {
  const dates = [...a.dates].sort(), recency = daysBetween(dates.at(-1)!, day), visits = dates.length;
  const gaps = dates.slice(1).map((d, i) => daysBetween(dates[i], d)), gap = gaps.length ? sum(gaps) / gaps.length : null;
  const nextDate = gap ? addDays(dates.at(-1)!, Math.round(gap)) : null;
  const due: CustomerInsight['due'] = !gap || !nextDate ? '' : nextDate < day ? (recency <= 2.5 * gap ? 'overdue' : '') : daysBetween(day, nextDate) <= 14 ? 'soon' : '';
  // Past its usual gap, a customer is less and less likely to come back; one visit says little, so time alone counts.
  const churn = gap ? 1 - Math.exp(-Math.max(0, recency - gap) / gap) : Math.min(0.95, recency / 400);
  const avgBill = a.bills ? a.billed / a.bills : 0, value12 = gap ? avgBill * Math.min(52, 365 / Math.max(gap, 7)) * (1 - churn) : avgBill * 0.3 * (1 - churn);
  const r = rScore(recency), f = fScore(a.visitsYear.size), m = mScore(a.spendYear), best = Math.max(...a.days);
  return { key: a.key, id: a.id, name: a.name, phone: a.phone, href: a.id ? `/customers/${a.id}` : undefined, visits, spend: a.spend, weight: a.weight, first: dates[0], last: dates.at(-1)!, recency, gap, nextDate, due, churn, segment: segmentOf(r, f, m, visits), r, f, m, value12, groups: [...a.groups].sort((x, y) => y[1] - x[1]).slice(0, 2).map(([g]) => g), avgBill, weekday: visits >= 3 && best >= 2 ? weekdays[a.days.indexOf(best)] : '' };
 }).sort((x, y) => y.value12 - x.value12);
 const repeat = list.filter(c => c.visits >= 2);
 const count = Object.fromEntries(Object.keys(segments).map(s => [s, 0])) as Record<Segment, number>;
 for (const c of list) count[c.segment]++;
 // Bought together: product groups on the same bill, more often than chance (lift over 1.2, on 3 bills or more).
 const n = baskets.length, single = new Map<string, number>(), both = new Map<string, number>();
 for (const b of baskets) { const g = [...b].sort(); g.forEach(x => single.set(x, (single.get(x) ?? 0) + 1)); for (let i = 0; i < g.length; i++) for (let j = i + 1; j < g.length; j++) { const k = `${g[i]}\u0000${g[j]}`; both.set(k, (both.get(k) ?? 0) + 1); } }
 const pairs: Pair[] = [...both].map(([k, c]) => { const [a, b] = k.split('\u0000'), na = single.get(a)!, nb = single.get(b)!; return { a, b, bills: c, lift: n ? c * n / (na * nb) : 0, confidence: c / Math.min(na, nb) }; }).filter(p => p.bills >= 3 && p.lift >= 1.2).sort((x, y) => y.lift * Math.log(1 + y.bills) - x.lift * Math.log(1 + x.bills)).slice(0, 8);
 return { list, repeatRate: list.length ? repeat.length / list.length : 0, medianGap: repeat.length ? median(repeat.map(c => c.gap!)) : null, count, pairs, baskets: n };
}
