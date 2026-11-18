// The shop's own number formats, so it carries no part of the app's.
const inr = new Intl.NumberFormat('en-IN', { style: 'currency', currency: 'INR', maximumFractionDigits: 2 });
const pct = new Intl.NumberFormat('en-IN', { maximumFractionDigits: 2 });
export const money = (paise: number) => inr.format(paise / 100);
export const grams = (mg: number) => `${(mg / 1000).toLocaleString('en-IN', { maximumFractionDigits: 3 })} g`;
export const percent = (bps: number) => `${pct.format(bps / 100)}%`;
export const day = (at: string) => new Intl.DateTimeFormat('en-IN', { day: '2-digit', month: 'short', year: 'numeric' }).format(new Date(at));
export const count = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString('en-IN')} ${n === 1 ? one : many}`;
