// A product's page on a shopping link (backend records.rs): its description in parts and its variants. Weights are milligrams,
// money paise, touch and wastage hundredths of a percent (9250 = 92.50%).
// A rate is for a gram ('g', also ''), a kilogram or a piece; a piece's rate is its price whatever it weighs, so its weight may be left out.
export type RateUnit = '' | 'g' | 'kg' | 'pc';
// From minQty pieces on, the variant costs this wastage and rate (0: its own rate).
export interface Tier { minQty: number; wastageBps: number; ratePaise: number }
export interface Variant { id: string; name: string; touchBps: number; wastageBps: number; ratePaise: number; rateUnit: RateUnit; tiers: Tier[] | null; weightMg: number; pricePaise: number; minQty: number; inStock: boolean }
// One part of a description: text, or text beside a photo.
export interface Block { text: string; image?: string }
