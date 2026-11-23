// The sample company the home page's live screens show (Mehta Gold & Silver, made up), and the sums its bill does, worked
// out as the app works them: fine = net weight × (touch + wastage) ÷ 100 (types.ts priceLine).
export const inr = (n: number) => '₹' + Math.round(n).toLocaleString('en-IN');
export const g3 = (n: number) => n.toFixed(3);
/** 0 before a, 1 after b, eased between: one part of a scene's clock. */
export const step = (t: number, a: number, b: number) => { const k = Math.min(1, Math.max(0, (t - a) / (b - a))); return 1 - Math.pow(1 - k, 3); };
/** As much of text as is typed by k (0–1). */
export const typed = (text: string, k: number) => text.slice(0, Math.round(text.length * Math.min(1, Math.max(0, k))));

export const rate = 7640; // ₹ a gram of fine
export const lines = [
 { product: 'Chain 22K', rack: 'A-3', weight: 25.34, touch: 91.6, wastage: 2, labour: 1800 },
 { product: 'Bangles 20K', rack: 'B-1', weight: 32.115, touch: 84, wastage: 3, labour: 1650 },
 { product: 'Ring 22K', rack: 'A-1', weight: 6.48, touch: 91.6, wastage: 4, labour: 800 },
].map(l => ({ ...l, fine: Math.round(l.weight * (l.touch + l.wastage) * 10) / 1000 }));
export const fineTotal = lines.reduce((s, l) => s + l.fine, 0);
export const labour = lines.reduce((s, l) => s + l.labour, 0);
export const metalValue = Math.round(fineTotal * rate);
export const gst = Math.round((metalValue + labour) * 0.03);
export const billTotal = metalValue + labour + gst;

// The payment that settles it: cash, UPI, and the rest as a fine cut at the day's rate.
export const cash = 150000, upi = 100000;
export const cutFine = Math.round(((billTotal - cash - upi) / rate) * 1000) / 1000;
export const cutValue = billTotal - cash - upi;

export const customers = ['Rathod Bullion', 'K. Soni & Sons', 'Patel Ornaments', 'Joshi Jewellers', 'Shah Chains', 'Desai Gold House'];
