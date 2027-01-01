// The unit this device's user types a rate in: ₹ a gram or ₹ a kilogram (the switch inside every rate box, RateInput.svelte).
// Kept apart for boxes that hold a rate a gram and for those of a metal weighed in kg (Settings → Metals), so choosing kg
// for a product's rate does not change how a silver bill asks for its own.
// Pages and papers (v2.26) read a rate in the same unit: with kg chosen in the box, a bill's lines on the screen and on its PDF say
// ₹ a kg too. Only the reading changes, never what is saved, so papers made after switching back read ₹ a gram again.
import { dateLabel, gramRateText, grams, moneyRate, type WorkShow } from './types';
export type RateUnit = 'g' | 'kg';
const key = (own: RateUnit) => `annexprime-rate-unit-${own}`;
const read = (own: RateUnit): RateUnit => { try { const v = localStorage.getItem(key(own)); return v === 'g' || v === 'kg' ? v : own; } catch { return own; } };
export const rateUnits = $state<Record<RateUnit, RateUnit>>({ g: read('g'), kg: read('kg') });
export function keepRateUnit(own: RateUnit, typed: RateUnit) { rateUnits[own] = typed; try { localStorage.setItem(key(own), typed); } catch { /* no storage: this visit only */ } }
/** A rate kept by the gram in words: "₹75,000.00 / kg", or "₹75.00" alone ("₹4.252" with a third decimal), as a gram's always read. */
export const rateSaid = (paise = 0, milli = 0) => `${gramRateText(rateUnits.g, paise, milli)}${rateUnits.g === 'kg' ? ' / kg' : ''}`;
/** How a work's figures read on the screen. */
export const workShown: WorkShow = { date: dateLabel, grams, rupees: moneyRate, rate: rateSaid };
