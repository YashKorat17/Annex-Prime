import { api, type Reply } from './api';
import type { Metal } from './types';
// Predictions (Rust stats service forecast.rs, GET /api/ai/forecast): sales and the MCX price predicted for tomorrow, 15 days, next month and
// 30 days, each horizon a blend of models weighted by their own errors, with the price's relations to sales and the record of
// predictions saved before. Amounts paise, weights mg, MCX prices paise a kilogram.

export type HorizonKey = 'day' | '15d' | 'month' | '30d';
export interface FcModel { key: string; name: string; weight: number; error: number; live?: number; value: number }
export interface FcHorizon { key: HorizonKey; from: string; to: string; value: number; low: number; high: number; last: number; error: number; live?: number; hits: number; judged: number; bias: number; tests: number; models: FcModel[] }
export interface FcDay { day: string; actual?: number; value?: number; low?: number; high?: number; price?: number }
export interface FcSales { ready: boolean; reason?: string; todaySoFar: number; todayValue: number; horizons: FcHorizon[]; days: FcDay[]; history: FcDay[]; priceEffect?: number }
export interface FcPoint { at: string; p: number }
export interface FcPrice { symbol: string; now: number; nowAt: string; expiry: string; change1: number; change7: number; change30: number; vol: number; horizons: FcHorizon[]; days: FcDay[]; hours: FcPoint[] | null; past: FcPoint[] }
export interface FcMove { key: 'falling' | 'steady' | 'rising'; days: number; index: number; amountIndex: number }
export interface FcLag { days: number; corr: number; p: number; n: number }
export interface FcBand { from: number; to: number; days: number; weight: number; amount: number; bills: number; index: number }
export interface FcGroup { key: string; label?: string; from: number; to: number; weight: number; amount: number; share: number; bills: number; avgPrice: number; priceGap: number; corr: number; p: number; lean: '' | 'high' | 'low'; touch: number; wastage: number; weeks: number }
export interface FcRelations { ready: boolean; reason?: string; weeks: number; corr: number; corrP: number; elasticity: number; elasticityP: number; r2: number; amountElasticity: number; amountElasticityP: number; moves: FcMove[]; lags: FcLag[]; bands: FcBand[]; purity: FcGroup[]; wastage: FcGroup[]; rates: FcGroup[]; rateType: string; products: FcGroup[] }
export interface FcMonth { month: string; amount: number; weight: number; bills: number; price: number }
export interface FcTrend { tau: number; p: number; slope: number }
export interface FcPatterns { weekday: number[]; weekdayWeight: number[]; monthPart: number[]; months: FcMonth[]; trend: FcTrend; trendShare: number; amountTrend?: FcTrend }
export interface FcData { bills: number; lines: number; saleDays: number; historyDays: number; firstDay: string; products: number; customers: number; mcxDays: number; mcxHours: number; saved: number; statistics: number }
export interface FcSaved { id: string; kind: 'sales' | 'profit' | 'price'; measure: string; horizon: HorizonKey; made: string; from: string; to: string; predicted: number; low: number; high: number; raw: number; status: string; actual: number; error: number; hit: boolean; judgedAt?: string }
export interface FcRecordRow { kind: 'sales' | 'profit' | 'price'; measure: string; horizon: HorizonKey; judged: number; hits: number; error: number; bias: number }
export interface FcRecord { saved: number; pending: number; judged: number; hits: number; accuracy: number; streak: number; rows: FcRecordRow[]; recent: FcSaved[] }
export interface Forecast { metal: Metal; imitation: boolean; today: string; symbol: string; mcxAt: string; computedAt: string; ms: number; data: FcData; sales: Record<string, FcSales>; profit?: Record<string, FcSales>; price?: FcPrice; relations: FcRelations; patterns: FcPatterns; record: FcRecord }

export const loadForecast = async (metal: Metal, fresh = false) => (await api<Reply<Forecast>>(`/ai/forecast?metal=${encodeURIComponent(metal)}${fresh ? '&fresh=1' : ''}`)).data;
