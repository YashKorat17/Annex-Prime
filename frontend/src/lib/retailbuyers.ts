import type { ERPRecord } from './types';

// Retail buyers remembered from the bills: a retail bill names its buyer on the bill (no customer record), so the
// buyers a counter has billed before are read back from those bills. A buyer is one phone number (its last 10
// digits, so +91 98765 43210 and 9876543210 are the same person); a bill with no phone counts by its name. The
// newest bill's name, business and city win, so a corrected spelling sticks. Every metal's bills count: the same
// person buys gold and silver.
export type RetailBuyer = { key: string; name: string; businessName: string; phones: string[]; city: string; state: string; bills: number; boughtPaise: number; owesPaise: number; last: string };

const digits = (s: string) => s.replace(/\D/g, '');
const phoneKey = (p: string) => digits(p).slice(-10);

export function retailBuyers(records: ERPRecord[]): RetailBuyer[] {
 const byKey = new Map<string, RetailBuyer & { at: string }>();
 const alias = new Map<string, string>(); // every phone of a buyer points at that buyer's key
 for (const r of records ?? []) {
  if (r?.kind !== 'retail' || r.is_delete || !(r.name ?? '').trim()) continue;
  const phones = (r.phones ?? []).filter(Boolean);
  const keys = phones.map(phoneKey).filter(k => k.length >= 7);
  const key = keys.map(k => alias.get(k)).find(Boolean) ?? keys[0] ?? `n:${r.name.trim().toLowerCase()}`;
  const at = `${r.date ?? ''}|${r.code ?? ''}`;
  const b = byKey.get(key) ?? { key, name: '', businessName: '', phones: [], city: '', state: '', bills: 0, boughtPaise: 0, owesPaise: 0, last: '', at: '' };
  b.bills++;
  b.boughtPaise += r.amountPaise || 0;
  b.owesPaise += Math.max(0, (r.amountPaise || 0) - (r.paidPaise || 0));
  if (at >= b.at) { b.at = at; b.last = r.date ?? ''; b.name = r.name; b.businessName = r.businessName ?? ''; b.city = r.city ?? ''; b.state = r.state ?? ''; }
  // The newest bill's numbers first, then any other number the buyer gave on an older bill.
  const known = new Set(b.phones.map(phoneKey));
  const fresh = phones.filter(p => !known.has(phoneKey(p)));
  b.phones = at === b.at ? [...phones, ...b.phones.filter(p => !phones.some(x => phoneKey(x) === phoneKey(p)))] : [...b.phones, ...fresh];
  for (const k of keys) alias.set(k, key);
  byKey.set(key, b);
 }
 return [...byKey.values()].map(({ at: _, ...b }) => b);
}

// The buyers that match what is typed in the name or phone box, best first (at most `max`). Digits match anywhere in
// a phone number; words match the start of a word of the name, business or city (any order). A buyer whose name or
// number starts with the text comes first, then the one billed most often, then the most recent.
export function matchBuyers(buyers: RetailBuyer[], text: string, max = 6): RetailBuyer[] {
 const q = text.trim().toLowerCase();
 if (!q) return [];
 const d = digits(q);
 const byPhone = d.length >= 3 && d.length >= q.replace(/[\s+()-]/g, '').length; // the text is a number
 const words = q.split(/\s+/).filter(Boolean);
 const scored: { b: RetailBuyer; s: number }[] = [];
 for (const b of buyers) {
  let s = 0;
  if (byPhone) {
   const hits = b.phones.map(digits);
   if (hits.some(p => p.startsWith(d) || p.slice(-10).startsWith(d))) s = 2;
   else if (hits.some(p => p.includes(d))) s = 1;
  } else {
   const name = b.name.toLowerCase(), all = `${name} ${b.businessName} ${b.city}`.toLowerCase().split(/\s+/);
   if (words.every(w => all.some(x => x.startsWith(w)))) s = name.startsWith(q) ? 2 : 1;
  }
  if (s) scored.push({ b, s });
 }
 return scored.sort((x, y) => y.s - x.s || y.b.bills - x.b.bills || y.b.last.localeCompare(x.b.last)).slice(0, max).map(x => x.b);
}

// The buyer a typed phone number already belongs to (its full number, 10 digits or more), if any.
export function buyerByPhone(buyers: RetailBuyer[], phones: string): RetailBuyer | undefined {
 const keys = phones.split(',').map(phoneKey).filter(k => k.length === 10);
 if (!keys.length) return undefined;
 return buyers.find(b => b.phones.some(p => keys.includes(phoneKey(p))));
}
