import { money, percent, rateToUnit, type ERPRecord, type Line, type WeightUnit } from './types';

// Price checks on a bill line, by who the party is to the business: a customer buys from it, a vendor sells to it.
// Selling to a customer warns below what the product was last bought at (rate, or touch + wastage for metal with
// touch); buying from a vendor warns above what it was last sold at; either warns when the rate is far from what this
// party (else anyone) last paid or was paid for it. Like the credit limits, they only warn: the bill can still be saved.

export interface PriceRef { rateType: string; ratePaise: number; finePct: number; date: string; code: string; party: string }
export interface PriceBook { sale?: PriceRef; buy?: PriceRef; partySale?: PriceRef; partyBuy?: PriceRef }

// How far from the last price a rate may go before it is called unusual, and how many points of touch + wastage.
const drift = 0.25, fineDrift = 200;

const refOf = (r: ERPRecord, l: Line): PriceRef => ({ rateType: l.rateType, ratePaise: l.ratePaise, finePct: l.touchBps + l.wastageBps, date: r.date, code: r.code, party: r.customerName });
const later = (a: PriceRef | undefined, r: ERPRecord) => !a || r.date > a.date;

// priceBook is each product's latest sale and purchase lines of this metal, of any party and of this one, from issued
// invoices, leaving out the bill being edited.
export function priceBook(records: ERPRecord[], metal: string, partyId: string, skipId = ''): Map<string, PriceBook> {
 const out = new Map<string, PriceBook>();
 for (const r of records) {
  if (r.kind !== 'invoices' || r.id === skipId || r.metal !== metal || r.status === 'draft' || r.is_delete) continue;
  const type = r.type || 'sales';
  const side = type === 'purchase' ? 'buy' : type === 'sales' || type === 'retail' ? 'sale' : '';
  if (!side) continue;
  for (const l of r.lines ?? []) {
   if (!l.productId || (!l.ratePaise && !l.touchBps)) continue;
   const b = out.get(l.productId) ?? {};
   if (later(b[side], r)) b[side] = refOf(r, l);
   const own = side === 'sale' ? 'partySale' : 'partyBuy';
   if (r.customerId === partyId && later(b[own], r)) b[own] = refOf(r, l);
   out.set(l.productId, b);
  }
 }
 return out;
}

const rateText = (rateType: string, paise: number, unit: WeightUnit) =>
 rateType === 'piece' ? `${money(paise)} a piece` : rateType === 'weight' ? `₹${rateToUnit(paise, unit).toLocaleString('en-IN', { maximumFractionDigits: 2 })} a ${unit}` : rateType === 'retail' ? `${money(paise)} labour a g` : `${money(paise)} a g`;
const when = (p: PriceRef) => `${p.code}${p.party ? `, ${p.party}` : ''}, ${p.date}`;

// checkLine says what is wrong with a line's price, or nothing. selling: a sale to a customer (false: a purchase from a
// vendor). touch: the metal has touch and fine (not an imitation metal or General).
export function checkLine(l: Line, book: PriceBook | undefined, selling: boolean, touch: boolean, unit: WeightUnit): string[] {
 if (!book) return [];
 const notes: string[] = [];
 const fine = l.touchBps + l.wastageBps;
 const same = (p?: PriceRef) => p && p.rateType === l.rateType && p.ratePaise > 0 ? p : undefined;
 if (selling) {
  const buy = book.buy;
  if (touch && buy && buy.finePct > 0 && fine > 0 && fine < buy.finePct) notes.push(`Touch + wastage ${percent(fine)} is below the ${percent(buy.finePct)} you bought it at (${when(buy)}): you get back less fine than you paid.`);
  const cost = same(buy);
  if (cost && l.ratePaise < cost.ratePaise) notes.push(`${rateText(l.rateType, l.ratePaise, unit)} is below the ${rateText(cost.rateType, cost.ratePaise, unit)} you bought it at (${when(cost)}): a sale at a loss.`);
 } else {
  const sale = book.sale;
  if (touch && sale && sale.finePct > 0 && fine > sale.finePct) notes.push(`Touch + wastage ${percent(fine)} is above the ${percent(sale.finePct)} you sell it at (${when(sale)}): no fine margin left.`);
  const price = same(sale);
  if (price && l.ratePaise > price.ratePaise) notes.push(`${rateText(l.rateType, l.ratePaise, unit)} is above the ${rateText(price.rateType, price.ratePaise, unit)} you sell it at (${when(price)}): no margin left.`);
 }
 // Far from what this party (else anyone) last paid or was paid for it: a slip of a digit, or a price worth a look.
 const usual = selling ? book.partySale ?? book.sale : book.partyBuy ?? book.buy;
 const was = same(usual);
 if (was && !notes.length) {
  const change = (l.ratePaise - was.ratePaise) / was.ratePaise;
  if (Math.abs(change) > drift) notes.push(`${rateText(l.rateType, l.ratePaise, unit)} is ${Math.round(Math.abs(change) * 100)}% ${change > 0 ? 'above' : 'below'} the ${rateText(was.rateType, was.ratePaise, unit)} ${selling ? 'it last sold at' : 'you last bought it at'} (${when(was)}).`);
 }
 if (touch && usual && usual.finePct > 0 && fine > 0 && !notes.length && Math.abs(fine - usual.finePct) > fineDrift) notes.push(`Touch + wastage ${percent(fine)} is far from the ${percent(usual.finePct)} ${selling ? 'it last sold at' : 'you last bought it at'} (${when(usual)}).`);
 return notes;
}

// partyNote warns when the party is saved as the other side: a sale to a vendor only, or a purchase from a customer only.
export function partyNote(party: Pick<ERPRecord, 'name' | 'partyType'> | undefined, selling: boolean): string {
 if (!party) return '';
 if (selling && party.partyType === 'vendor') return `${party.name} is saved as a vendor: check that this sale and its prices are right, or make it a purchase.`;
 if (!selling && party.partyType === 'customer') return `${party.name} is saved as a customer: check that this purchase and its prices are right, or make it a sale.`;
 return '';
}
