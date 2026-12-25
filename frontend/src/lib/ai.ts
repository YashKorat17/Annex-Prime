import { api, type Reply } from './api';
import type { Metal } from './types';
// What the server's models say that the app works with (backend insights.rs, ai.rs, workdue.rs): the reorder plan with each
// product's demand, for the Low stock tab and its slip, the purchase orders made from it, and when works should be done. What
// people read of the rest is on the Statistics page (statistics.ts).
// Amounts are paise, weights and fine milligrams, dates YYYY-MM-DD.

export type Trend = 'rising' | 'falling' | 'steady' | 'new' | '';
export type DemandClass = '' | 'smooth' | 'erratic' | 'intermittent' | 'lumpy';
export interface Demand {
 id: string; name: string; code: string; group: string; stock: number; perDay: number; next30: number; prob7: number; prob30: number; nextIn: number | null;
 lastSold: string; sales: number; trend: Trend; trendP: number; slope: number; class: DemandClass; method: string; adi: number; cv2: number; sigma: number;
 cover: number | null; sold30: number; sold90: number; sold365: number; returned: number; committed: number; onOrder: number; waiting: number;
 rhythm?: Rhythm;
}
// rhythm: a product's weekly sold / not-sold pattern by Berlekamp–Massey (regular: complexity a quarter of the weeks or
// less; next: a sale expected next week; hits of tested: its week-by-week calls that came true).
export interface Rhythm { regular: boolean; complexity: number; weeks: number; next: boolean; hits: number; tested: number; pattern: string }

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
