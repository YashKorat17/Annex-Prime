import { api, type Reply } from './api';
import type { Metal } from './types';
// AnnexOne AI is worked out on the server (backend ai.rs and aimath.rs) from the company's bills of one metal: an ensemble
// sales forecast, demand by product with its class, trend test and chance of a sale, customers by the BG/NBD and Gamma-Gamma
// models, and the reorder plan. This page only shows it; it loads when the page opens and when a reorder option is changed.
// Amounts are paise, weights and fine milligrams, dates YYYY-MM-DD.

export type Measure = 'amount' | 'weight' | 'fine';
export interface Range { value: number; low: number; high: number }
export interface DayValue { date: string; value: number; low?: number; high?: number }
export interface MonthValue { month: string; actual?: number; forecast?: number; low?: number; high?: number }
export interface ModelScore { name: string; weight: number; error: number }
// Mann-Kendall: Kendall's tau, the two-sided p-value and Sen's slope (a week, for weekly series).
export interface TrendTest { tau: number; p: number; slope: number }
export interface SalesForecast {
 ready: boolean; early?: boolean; method: string; festival: boolean; days: DayValue[]; history: DayValue[]; next7: Range; next30: Range; next90: Range; last30: number;
 change: number | null; accuracy: number | null; weekday: number[]; months: MonthValue[]; models: ModelScore[]; trend: TrendTest; trendShare: number;
}

export type Trend = 'rising' | 'falling' | 'steady' | 'new' | '';
export type DemandClass = '' | 'smooth' | 'erratic' | 'intermittent' | 'lumpy';
export const demandClasses: Record<DemandClass, string> = { smooth: 'Smooth', erratic: 'Erratic', intermittent: 'Now and then', lumpy: 'Lumpy', '': '—' };
export interface Demand {
 id: string; name: string; code: string; group: string; stock: number; perDay: number; next30: number; prob7: number; prob30: number; nextIn: number | null;
 lastSold: string; sales: number; trend: Trend; trendP: number; slope: number; class: DemandClass; method: string; adi: number; cv2: number; sigma: number;
 cover: number | null; sold30: number; sold90: number; sold365: number; returned: number; committed: number; onOrder: number; waiting: number;
 rhythm?: Rhythm;
}
// The analytics engine's models on the AI page's own tabs (backend intel.rs); each is absent until its model runs.
// rhythm: a product's weekly sold / not-sold pattern by Berlekamp–Massey (regular: complexity a quarter of the weeks or
// less; next: a sale expected next week; hits of tested: its week-by-week calls that came true).
export interface Rhythm { regular: boolean; complexity: number; weeks: number; next: boolean; hits: number; tested: number; pattern: string }
// hold, target: the group's share of stock now and by Black–Litterman; move: mg to add (negative: cut) for the same total.
export interface GroupDemand { group: string; next30: number; stock: number; products: number; rising: number; hold?: number; target?: number; move?: number }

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
// A customer in one measure: amount (paise) or fine (mg).
export interface CustomerMeasure { spend: number; avgBill: number; value12: number; m: number; segment: Segment }
export interface CustomerInsight {
 key: string; id?: string; name: string; phone: string; visits: number; first: string; last: string; recency: number; gap: number | null; nextDate: string;
 due: '' | 'overdue' | 'soon'; alive: number; churn: number; expected12: number; r: number; f: number; amount: CustomerMeasure; fine: CustomerMeasure;
 weight: number; groups: string[]; weekday: string;
 buy30?: number; // the chance they buy in the next 30 days (gradient-boosted trees)
}
export interface Pair { a: string; b: string; bills: number; lift: number; confidence: number }
export interface CustomerReport {
 list: CustomerInsight[]; total: number; repeatRate: number; medianGap: number | null;
 totalValue12?: { amount: number; fine: number };
 count: Record<'amount' | 'fine', Partial<Record<Segment, number>>>;
 pairs: Pair[]; baskets: number; model: string;
 buyAuc?: number; // how well buy30 ranked customers on held-out weeks (0.5 a coin toss, 1 perfect)
 pay?: PayInsight;
}
// How long credit bills take to be paid (Metropolis–Hastings): median days with its 90% credible range, the share paid
// within 30 days, and what open bills owe and should bring in over 30 days (paise).
export interface PayInsight { median: number; low: number; high: number; within30: number; paid: number; open: number; openDue: number; collect30: number }
export interface PaymentMatch { payment: string; paymentId: string; customer: string; customerId: string; invoices: string[]; by: 'amount' | 'fine'; paise?: number; fineMg?: number }
// regime: the sales regime today (hidden Markov model); rate: the fine rate today and in 7 days, paise a gram (Gaussian
// process); matches: payments that exactly pay a set of open invoices.
export interface EngineBrief {
 regime?: { state: 'quiet' | 'normal' | 'busy'; runDays: number; busyTomorrow: number; states: number };
 rate?: { now: number; nowSd: number; ahead: number; aheadSd: number };
 matches?: PaymentMatch[];
}
export interface AIPredictionRecord {
 id: string; metal: Metal; kind: 'sales_forecast' | 'demand' | 'reorder' | 'customers' | string; measure?: string;
 targetId?: string; targetName: string; madeDay: string; targetDay: string; horizonDays: number;
 rawPredicted: number; predicted: number; low?: number; high?: number; status: 'pending' | 'evaluated';
 actual?: number; absError?: number; pctError?: number; withinRange?: boolean; achieved: boolean; note?: string; evaluatedAt?: string; createdAt: string;
}
export interface AIKindStats {
 total: number; evaluated: number; pending: number; achievements: number; errors: number;
 accuracyPct: number; meanPctError: number; biasFactor: number; rangeScale: number;
}
export interface ErrorPoint {
 day: string; kind: string; targetName: string; predicted: number; actual: number; pctError: number; achieved: boolean;
}
export interface AIStatistics {
 database: string; empty: boolean; totalPredictions: number; evaluated: number; pending: number;
 achievements: number; errors: number; accuracyPct: number; meanPctError: number; streak: number;
 byKind: Record<string, AIKindStats>; recent: AIPredictionRecord[]; errorHistory?: ErrorPoint[]; note?: string;
}
export interface PatternItem {
 id: string; kind: string; title: string; detail: string; metric?: string; impact?: 'positive' | 'negative' | 'neutral';
}
export interface PatternsReport {
 items: PatternItem[]; monthPart: number[]; monthProfit: number[];
 bestWeekday?: string; slowWeekday?: string; peakMonth?: string; errorTrend?: string;
}
// The checked patterns (the server's internal/patterns, kept in the statistics database with each day's check).
export type PatternStatus = 'active' | 'weak' | 'error' | 'learning';
export interface PatternCheck { from: string; to: string; days: number; baseError: number; withError: number; gain: number }
export interface FoundPattern {
 id: string; kind: 'weekday' | 'monthday' | 'yearly' | 'festival'; title: string; detail: string; labels: string[]; factors: number[];
 support: number; strength: number; status: PatternStatus; problem?: string; check?: PatternCheck; uses: string[]; capped?: number; next?: string;
 history: { checks: number; used: number; errors: number; weak: number; since?: string; recent: { day: string; status: PatternStatus; gain: number }[] };
}
export interface Insights {
 metal: Metal; imitation: boolean; today: string;
 forecast: { amount: SalesForecast; weight: SalesForecast; fine?: SalesForecast };
 profitForecast?: { amount: SalesForecast; fine?: SalesForecast };
 demand: Demand[]; groups: GroupDemand[]; customers: CustomerReport; engine?: EngineBrief;
 statistics?: AIStatistics; patterns?: PatternsReport;
 /** Series (sales:amount, sales:weight, sales:fine, profit:amount, profit:fine) → its checked patterns. */
 patternBook?: Record<string, FoundPattern[]>;
}

// Reordering, step by step: demand and trend, lead time, the supplier with the best margin, the purity mix, when stock runs out.
export interface LeadStats { days: number; sigma: number; p90: number; n: number; source: 'supplier' | 'company' | 'default' }
// source: product (bought it from them), group (others of its group) or orders (only ordered it from them so far). ordered, orders,
// lastOrder, lastQty and usualQty: past purchase orders of it to them; who it is usually ordered from comes first.
export interface VendorPick {
 id: string; name: string; onAes: boolean; aesName: string; source: 'product' | 'group' | 'orders'; bought: number; buys: number; lastDate: string;
 finePct: number; labour: number; margin: number | null; fineMargin: number; lead: LeadStats; wastageBps: number; ratePaise: number; rateType: string;
 ordered: number; orders: number; lastOrder: string; lastQty: number; usualQty: number;
}
export interface PurityShare { touchBps: number; share: number; weightMg: number }
// idle: no demand at all (listed only when every product is asked for, as the low stock tab does).
export type Urgency = 'now' | 'soon' | 'planned' | 'ok' | 'over' | 'idle';
// purity: the touches to buy (sales blended with past orders); salesMix: the touches customers buy, by share, every one.
// usualQty: the usual size of a past order of it; qtyBasis usual: the order is that size, which demand takes.
export interface ReorderItem extends Demand {
 position: number; lead: LeadStats; daily: number; safety: number; point: number; upTo: number; qty: number; planQty: number; orderIn: number | null;
 orderBy: string; stockoutIn: number | null; urgency: Urgency; vendor: VendorPick | null; vendors: VendorPick[] | null; purity: PurityShare[];
 salesMix: PurityShare[] | null; usualQty: number; qtyBasis: 'demand' | 'usual';
 learned?: LearnedRule;
}
// A weekly stock rule learned by Q-learning in a simulator of the product's own weekly sales, at the plan's service level:
// order up to upTo (mg) when stock is at or under at; fill: the share of demand it served; better: it cost no more than the
// base-stock rule (baseUpTo).
export interface LearnedRule { upTo: number; at: number; fill: number; better: boolean; baseUpTo: number }
export interface ReorderPlan { metal: Metal; imitation: boolean; today: string; service: number; cover: number; lead: LeadStats; defaultLead: number; fineRatePaise: number; items: ReorderItem[] }
export interface ReorderOptions { lead: number; cover: number; service: number }
export interface ReorderSent { id: string; code: string; vendor: string; onAes: boolean; aesName: string; lines: number }
// A purchase order to make: to a supplier or any customer, with an optional due date and notes; each line may carry the name the
// party knows the product by (label) and a comment for them (note). remind: Annex Reminder reminds of it on its due date.
export interface PurchaseOrder { vendorId: string; dueDate?: string; notes?: string; remind?: boolean; lines: { productId: string; touchBps: number; touchToBps?: number; weightMg: number; pieces?: number; label?: string; note?: string; lowFor?: string[] }[] }

export const weekdays = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];
export const loadInsights = async (metal: Metal, fresh = false) => (await api<Reply<Insights>>(`/ai?metal=${encodeURIComponent(metal)}${fresh ? '&fresh=1' : ''}`)).data;
export const loadStatistics = async (metal: Metal) => (await api<Reply<AIStatistics>>(`/ai/statistics?metal=${encodeURIComponent(metal)}`)).data;
// every: list every product, those without demand too (the low stock tab).
export const loadReorder = async (metal: Metal, o: ReorderOptions, every = false) => (await api<Reply<ReorderPlan>>(`/ai/reorder?metal=${encodeURIComponent(metal)}&lead=${o.lead}&cover=${o.cover}&service=${o.service}${every ? '&all=1' : ''}`)).data;
export const sendReorder = (metal: Metal, orders: PurchaseOrder[]) => api<Reply<ReorderSent[]>>('/ai/reorder', 'POST', { metal, orders });

// Unfinished works (backend workdue.rs): each one's expected days from its date, learned per template from the company's finished works with a
// return date (a line through days against the weight given, blended with the template's starting days, and the employee's usual pace), its due
// date and the days it is late. learned: how many finished works taught its template (0: the starting days alone); pace: 1.2 is 20% slower.
// A template's days are for a work of its usual weight; perTenGrams: the days each 10 g more adds.
export interface WorkDue { id: string; days: number; dueDate: string; late: number; learned: number; pace: number }
export interface TemplateDue { templateId: string; start: number; learned: number; days: number; usualGrams: number; perTenGrams: number }
export interface WorkDueReport { today: string; works: WorkDue[]; templates: TemplateDue[] }
export const loadWorkDue = async () => (await api<Reply<WorkDueReport>>('/ai/works')).data;

export interface SummaryTiles {
  salesPaise: number;
  soldBills: number;
  weightMg: number;
  piecesSold: number;
  fineMg: number;
  avgBillPaise: number;
  buyersCount: number;
}

export interface ProfitSummaryRow {
  id: string;
  name: string;
  sub: string;
  href: string;
  net: number;
  fine: number;
  amount: number;
  retail: number;
  /** The fine part of retail bills' profit (also counted in fine), worked out as on invoices. */
  retailFine?: number;
  usedGeneral: boolean;
}

export interface MissingProductRow {
  id: string;
  name: string;
  sub: string;
  href: string;
  tags: string[];
  uncounted: string[];
  coveredByGeneral: boolean;
  soldMg: number;
  saleRatePaise: number;
  purchaseRatePaise: number;
  saleWastageBps: number;
  purchaseWastageBps: number;
  /** The figures the product has of its own (saleRate, buyRate, saleWstg, buyWstg): they win over Statistics' own. */
  own?: string[];
}

export interface WorkProfitRow {
  name: string;
  steps: number;
  works: number;
  earned: number;
  cost: number;
  profit: number;
}

export interface SummaryMonthlyPoint {
  month: string;
  actual?: number;
  trendForecast?: number;
}

export interface SummaryRankingRow {
  id: string;
  name: string;
  sub: string;
  href: string;
  weight: number;
  fine: number;
  amount: number;
  billCount: number;
}

export interface GroupRankRow {
  name: string;
  value: number;
}

export interface PaceSummaryRow {
  id: string;
  name: string;
  sub: string;
  href: string;
  perDay: number;
  stock: number;
  days: number | null;
  need: number;
}

export interface LowSummaryRow {
  key: string;
  id: string;
  name: string;
  label: string;
  href: string;
  held: number;
  min: number;
  priority: string;
}

export interface LowRackRow {
  id: string;
  name: string;
  code: string;
  href: string;
  weightMg: number;
  limitMg: number;
}

export interface StatisticsSummaryReport {
  metal: Metal;
  imitation: boolean;
  today: string;
  from: string;
  to: string;
  tiles: SummaryTiles;
  profits: ProfitSummaryRow[];
  fallbackLines: number;
  missingProducts: MissingProductRow[];
  workProfits: WorkProfitRow[];
  monthlySales: SummaryMonthlyPoint[];
  monthlyProfit: SummaryMonthlyPoint[];
  topProducts: SummaryRankingRow[];
  topCustomers: SummaryRankingRow[];
  byGroup: GroupRankRow[];
  runningOut: PaceSummaryRow[];
  slow: PaceSummaryRow[];
  lowStock: LowSummaryRow[];
  lowRacks: LowRackRow[];
}

export interface SummaryQueryParams {
  metal: Metal;
  period: string;
  from?: string;
  to?: string;
  measure?: string;
  profitKind?: string;
  missingScope?: string;
  fresh?: boolean;
}

export const loadStatisticsSummary = async (params: SummaryQueryParams): Promise<StatisticsSummaryReport> => {
  const qs = new URLSearchParams({ metal: params.metal, period: params.period });
  if (params.from) qs.set('from', params.from);
  if (params.to) qs.set('to', params.to);
  if (params.measure) qs.set('measure', params.measure);
  if (params.profitKind) qs.set('profitKind', params.profitKind);
  if (params.missingScope) qs.set('missingScope', params.missingScope);
  if (params.fresh) qs.set('fresh', '1');
  return (await api<Reply<StatisticsSummaryReport>>(`/ai/statistics/summary?${qs.toString()}`)).data;
};

// The analytics engine (backend intel.rs, algorithms/quant): every model of the business's list, matched to the
// data it fits. Each runs once the books hold what it needs (its gate), waits with how far along they are, or says why it never
// applies. Reports are worked out live and kept in Redis until the books change; a changed book is worked out again in the
// background and the page is told (live area "intel"). fresh works it out again now. Results are in rupees and grams.
export type ModelStatus = 'active' | 'waiting' | 'never' | 'failed';
export interface ModelFact { label: string; value: string }
export interface AnalyticsModel { id: string; name: string; covers: string[]; reads?: string; answers?: string; status: ModelStatus; need?: string[]; progress: number; summary?: string; facts?: ModelFact[]; result?: unknown; ms: number }
export interface ModelsProfile { historyDays: number; saleDays: number; bills: number; weeks: number; products: number; productsSold: number; customers: number; rateReadings: number; rateSpanDays: number; paidBills: number; openBills: number; unlinkedPayments: number; stockGrams: number; stockFineGrams: number; firstDay?: string }
export interface ModelsReport { metal: Metal; today: string; version: string; computedAt: string; ms: number; cached: boolean; profile: ModelsProfile; counts: { active: number; waiting: number; never: number; failed: number }; models: AnalyticsModel[] }
export const loadModels = async (metal: Metal, fresh = false) => (await api<Reply<ModelsReport>>(`/ai/models?metal=${encodeURIComponent(metal)}${fresh ? '&fresh=1' : ''}`)).data;
