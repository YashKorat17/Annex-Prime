import { getMCXPrices, type MCXPrices } from './api';
import type { WeightUnit } from './types';

// MCX prices arrive as rupee strings a kilogram for both metals (backend mcx.go); these show them as people read them.
export const mcxInr = (v?: string) => { const n = Number(v); return v && Number.isFinite(n) ? `₹${n.toLocaleString('en-IN', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}` : '--'; };
// A kilogram's price for part of it: 10 g (gold is traded a 10 grams) or 1 g.
export const mcxPer = (v: string | undefined, g: number) => { const n = Number(v); return v && Number.isFinite(n) ? mcxInr(String(n * g / 1000)) : '--'; };
// The quotes, kept half a minute here (the API keeps them a minute), so Alt+Shift+G and S answer at once when pressed again.
let kept: { at: number; data: MCXPrices } | null = null;
export async function mcxRates(): Promise<MCXPrices> {
 if (kept && Date.now() - kept.at < 30_000) return kept.data;
 const data = (await getMCXPrices()).data;
 kept = { at: Date.now(), data };
 return data;
}
// Alt+Shift+G and Alt+Shift+S (App.svelte): the MCX Gold or Silver rate, rupees a gram or a kilogram as the metal's weight unit
// is set (Settings → Metals), typed into the field being typed in, as if typed there, so the form's own sums follow. Without such
// a field it only answers the rate.
const typed = (t: EventTarget | null) => t instanceof HTMLTextAreaElement ? t : t instanceof HTMLInputElement && !['checkbox', 'radio', 'button', 'submit', 'reset', 'file', 'date', 'datetime-local', 'month', 'week', 'time', 'hidden', 'range', 'color', 'image'].includes(t.type) ? t : null;
export async function fillMcxRate(metal: 'Gold' | 'Silver', unit: WeightUnit, target: EventTarget | null) {
 const q = (await mcxRates())[metal === 'Gold' ? 'gold' : 'silver'];
 const kg = Number(q.lastPrice);
 if (!Number.isFinite(kg) || kg <= 0) throw new Error(`The MCX ${metal.toLowerCase()} rate is not available right now`);
 const value = (unit === 'kg' ? kg : kg / 1000).toFixed(2), field = typed(target);
 const put = !!field && !field.readOnly && !field.disabled;
 if (put) { field.value = value; field.dispatchEvent(new Event('input', { bubbles: true })); field.dispatchEvent(new Event('change', { bubbles: true })); }
 return { value, put, expiry: q.expiry };
}
// Days from today to a YYYY-MM-DD expiry: "today", "tomorrow", "in 12 days".
export const mcxDaysTo = (date: string) => {
 const d = Math.round((new Date(`${date}T12:00:00`).getTime() - new Date(new Date().toDateString() + ' 12:00:00').getTime()) / 86400000);
 return d <= 0 ? 'today' : d === 1 ? 'tomorrow' : `in ${d} days`;
};
