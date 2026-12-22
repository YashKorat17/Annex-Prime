// The unit this device's user types a rate in: ₹ a gram or ₹ a kilogram (the switch inside every rate box, RateInput.svelte).
// Kept apart for boxes that hold a rate a gram and for those of a metal weighed in kg (Settings → Metals), so choosing kg
// for a product's rate does not change how a silver bill asks for its own.
export type RateUnit = 'g' | 'kg';
const key = (own: RateUnit) => `annexprime-rate-unit-${own}`;
const read = (own: RateUnit): RateUnit => { try { const v = localStorage.getItem(key(own)); return v === 'g' || v === 'kg' ? v : own; } catch { return own; } };
export const rateUnits = $state<Record<RateUnit, RateUnit>>({ g: read('g'), kg: read('kg') });
export function keepRateUnit(own: RateUnit, typed: RateUnit) { rateUnits[own] = typed; try { localStorage.setItem(key(own), typed); } catch { /* no storage: this visit only */ } }
