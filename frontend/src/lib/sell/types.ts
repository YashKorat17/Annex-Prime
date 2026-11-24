// A product's page on a shopping link (backend sellparts.go): its description in parts and its variants. Weights are milligrams,
// money paise, touch and wastage hundredths of a percent (9250 = 92.50%).
// A rate is for a gram ('g', also ''), a kilogram or a piece; a piece's rate is its price whatever it weighs, so its weight may be left out.
export type RateUnit = '' | 'g' | 'kg' | 'pc';
export const rateUnits: [RateUnit, string][] = [['g', 'a gram'], ['kg', 'a kg'], ['pc', 'a piece']];
// From minQty pieces on, the variant costs this wastage and rate (0: its own rate).
export interface Tier { minQty: number; wastageBps: number; ratePaise: number }
export interface Variant { id: string; name: string; touchBps: number; wastageBps: number; ratePaise: number; rateUnit: RateUnit; tiers: Tier[] | null; weightMg: number; pricePaise: number; minQty: number; inStock: boolean }
// One part of a description: text, or text beside a photo.
export interface Block { text: string; image?: string }

type Priced = Pick<Variant, 'pricePaise' | 'weightMg' | 'ratePaise' | 'touchBps' | 'wastageBps'> & { rateUnit?: RateUnit; tiers?: Tier[] | null };
// The wastage and rate of the highest tier an order of qty pieces reaches.
export function at<T extends Priced>(v: T, qty: number): T {
 let best = 0, out = v;
 for (const t of v.tiers ?? []) if (t.minQty > best && qty >= t.minQty) { best = t.minQty; out = { ...out, wastageBps: t.wastageBps, ratePaise: t.ratePaise > 0 ? t.ratePaise : v.ratePaise }; }
 return out;
}
// A fixed price; a piece's rate; else fine (weight × (touch + wastage)) at the rate a gram or kilogram of fine, or weight × rate with
// no touch. 0 is price on request (no rate, or no weight on a weight rate).
export function unitPaise(v: Priced) {
 if (v.pricePaise > 0) return v.pricePaise;
 if (v.ratePaise <= 0) return 0;
 if (v.rateUnit === 'pc') return v.ratePaise;
 if (v.weightMg <= 0) return 0;
 const per = v.rateUnit === 'kg' ? 1_000_000 : 1000;
 if (v.touchBps <= 0) return Math.round(v.weightMg * v.ratePaise / per);
 return Math.round(Math.round(v.weightMg * (v.touchBps + v.wastageBps) / 10000) * v.ratePaise / per);
}
export const unitLabel = (u: RateUnit | undefined) => u === 'kg' ? 'kg' : u === 'pc' ? 'piece' : 'g';
export const blankVariant = (): Variant => ({ id: '', name: '', touchBps: 0, wastageBps: 0, ratePaise: 0, rateUnit: '', tiers: [], weightMg: 0, pricePaise: 0, minQty: 0, inStock: true });

const inr = new Intl.NumberFormat('en-IN', { style: 'currency', currency: 'INR', maximumFractionDigits: 2 });
export const money = (paise: number) => inr.format(paise / 100);
