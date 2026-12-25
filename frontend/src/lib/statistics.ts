import { api, type Reply } from './api';
import type { Metal } from './types';
// What the Statistics page reads (backend plain.rs): the server keeps the mathematics and sends what comes of it. main figures
// (sales, profit, sold) are fine milligrams for gold and silver, and paise for an imitation metal; amounts are paise, weights
// milligrams, dates YYYY-MM-DD.

export interface Trade { sales: number; amountPaise: number; profit: number; labourPaise: number; bills: number }
/** before: the profit of as many days just before; null when the books do not reach back that far. */
export interface Frame extends Trade { key: string; from: string; to: string; before: number | null }
/** id: the customer's own record; blank for a buyer known by the number or name on their bills alone. */
export interface TopCustomer extends Trade { key: string; id: string; name: string }
export interface Earned { metal: Metal; imitation: boolean; today: string; frames: Frame[]; period: Frame; chart: { at: string; sales: number; profit: number }[]; customers: TopCustomer[] | null }

/** last: what the same number of days just gone came to. */
export interface ProfitAhead { key: 'day' | '15d' | '30d' | 'month'; from: string; to: string; value: number; low: number; high: number; last: number; days: number }
/** times: the last 14 days against its usual 14; 9.99 when it did not sell before. */
export interface Trending { id?: string; name: string; code?: string; times: number; sold: number; bills: number }
export interface Refill {
 id: string; name: string; code: string; when: 'now' | 'soon' | 'planned'; stockMg: number; onOrderMg: number; lastsDays: number | null; orderBy: string; buyMg: number;
 vendor: { id: string; name: string } | null; touches: { touchBps: number; weightMg: number }[];
}
export interface WeightRow { id: string; name: string; code: string; nextMg: number; lastMg: number; stockMg: number }
/** price: MCX now and in 30 days, paise a kg; null where the metal has none. */
export interface Weights { price: { nowPaise: number; thenPaise: number; changePct: number } | null; nextMg: number; rows: WeightRow[] }
export interface Expected { ahead: ProfitAhead[] | null; trending: { products: Trending[]; categories: Trending[] }; refill: Refill[]; weights: Weights }

export const loadEarned = async (metal: Metal, from: string, to: string) => (await api<Reply<Earned>>(`/ai/plain?metal=${encodeURIComponent(metal)}&from=${from}&to=${to}`)).data;
export const loadExpected = async (metal: Metal) => (await api<Reply<Expected>>(`/ai/plain/ahead?metal=${encodeURIComponent(metal)}`)).data;
