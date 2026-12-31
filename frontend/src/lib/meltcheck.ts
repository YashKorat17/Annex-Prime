// Is a melting's weight difference like the ones before it, and what will the next one lose? Every melt loses a little, and how
// much depends on the workshop and on how much went in, so no fixed limit fits: a difference is judged, and guessed before it is
// known, by the same company's other meltings of that metal.

/** A melting weighed before and after, as the server lists them, newest first. diffMg is below zero for a loss. */
export interface WeighedMelt { id: string; code: string; name: string; date: string; inputMg: number; diffMg: number }

/**
 * ok: like the others, or a smaller loss than theirs. high: more was lost than the others lose. gain: more came out than
 * went in, which the others do not show. few: fewer than three others of about this weight, too little to judge by.
 */
export interface MeltCheck {
 state: 'ok' | 'high' | 'gain' | 'few';
 /** How many other meltings it was judged by (for few: how many of about this weight there are), and whether they are the
  *  ones of about the same weight. */
 count: number; similar: boolean;
 /** What is usual for this input, and the biggest loss still like the others (both signed, a loss below zero). */
 usualMg: number; limitMg: number;
 /** The other meltings nearest in weight, for the page to show beside this one. */
 near: WeighedMelt[];
}

/**
 * What a melting will likely differ by, said before it is weighed after the melt. ready: false while fewer than three others
 * were weighed before and after (count says how many were). All three are signed, a loss below zero: usualMg is the likeliest,
 * and four of five of the others lie from mostMg (the bigger loss) to leastMg.
 */
export interface MeltGuess { ready: boolean; count: number; similar: boolean; usualMg: number; mostMg: number; leastMg: number }

/** Meltings of about one weight: from this many mg up to the next band's. usual and average as in MeltLosses. */
export interface LossBand { fromMg: number; toMg: number; count: number; usual: number; average: number }

/**
 * What a company's meltings lose, as shares of what went in (0.004 is 0.4%, below zero for a loss). usual: the middle melting.
 * average: all that was lost over all that went in, so a big melt counts for more. least and most: four of five lie between them.
 * off: how far the guess would have been from what came out, on average, for the newest meltings, each guessed from the ones before
 * it alone (tried of them); null while none could be.
 */
export interface MeltLosses { count: number; usual: number; average: number; least: number; most: number; off: number | null; tried: number; bands: LossBand[] }

export const enough = 3;
const middle = (sorted: number[]) => { const h = sorted.length >> 1; return sorted.length % 2 ? sorted[h] : (sorted[h - 1] + sorted[h]) / 2; };
const up = (a: number, b: number) => a - b;
const shareOf = (x: WeighedMelt) => x.diffMg / x.inputMg;
// The value a part of the way (0.1: a tenth) through a sorted list, between two of them where it falls between.
const at = (sorted: number[], part: number) => { const i = (sorted.length - 1) * part, low = Math.floor(i); return sorted[low] + (sorted[Math.min(low + 1, sorted.length - 1)] - sorted[low]) * (i - low); };

// The meltings one is measured by. About the same weight: from half of it to double; with fewer than three of these, those of
// every weight. The newest thirty say how the workshop melts now.
function measure(id: string, inputMg: number, all: WeighedMelt[]) {
 const others = all.filter(x => x.id !== id && x.inputMg > 0);
 const alike = others.filter(x => x.inputMg * 2 >= inputMg && x.inputMg <= inputMg * 2);
 const similar = alike.length >= enough;
 return { others, alike: alike.length, similar, by: (similar ? alike : others).slice(0, 30) };
}

export function checkMelt(id: string, inputMg: number, diffMg: number, all: WeighedMelt[]): MeltCheck {
 const { others, alike, similar, by } = measure(id, inputMg, all);
 const near = [...others].sort((a, b) => Math.abs(a.inputMg - inputMg) - Math.abs(b.inputMg - inputMg)).slice(0, 5);
 const few: MeltCheck = { state: 'few', count: alike, similar, usualMg: 0, limitMg: 0, near };
 if (by.length < enough) return few;
 // The usual share is the middle one, and the room around it how far the others lie from it, so one melting typed wrong
 // moves neither. There is always room for half of the usual loss and for 0.1% of the weight: scales differ that much.
 const least = 0.001;
 const judge = (values: number[], floor: number) => {
  const sorted = values.sort(up), usual = middle(sorted);
  const spread = middle(sorted.map(x => Math.abs(x - usual)).sort(up)) * 1.4826;
  const room = Math.max(2.5 * spread, Math.abs(usual) / 2, floor);
  return { usual, low: Math.min(usual - room, -floor), high: usual + room };
 };
 const share = judge(by.map(shareOf), least);
 const usualMg = Math.round(share.usual * inputMg), limitMg = Math.round(share.low * inputMg);
 const gain = diffMg > 0 && diffMg > share.high * inputMg;
 if (similar) return { state: diffMg < limitMg ? 'high' : gain ? 'gain' : 'ok', count: by.length, similar, usualMg, limitMg, near };
 // Meltings of other weights say less: a small melt loses a larger share than a big one, and a big one more grams. So a loss
 // is called too big by them only when it is, by share and by grams both; anything less stays unanswered.
 const farMg = Math.min(limitMg, Math.round(judge(by.map(x => x.diffMg), least * inputMg).low));
 return diffMg < farMg ? { state: 'high', count: by.length, similar, usualMg: 0, limitMg: farMg, near } : gain ? { ...few, state: 'gain', count: by.length } : few;
}

/** The likely difference of a melting that is not weighed yet, by the same meltings checkMelt judges it by once it is. */
export function guessMelt(id: string, inputMg: number, all: WeighedMelt[]): MeltGuess {
 const { similar, by } = measure(id, inputMg, all);
 if (by.length < enough) return { ready: false, count: by.length, similar: false, usualMg: 0, mostMg: 0, leastMg: 0 };
 const sorted = by.map(shareOf).sort(up), mg = (share: number) => Math.round(share * inputMg);
 return { ready: true, count: by.length, similar, usualMg: mg(middle(sorted)), mostMg: mg(at(sorted, 0.1)), leastMg: mg(at(sorted, 0.9)) };
}

// The weights a workshop thinks in, in mg: up to 100 g, 100 to 250 g, and so on to a hundred kilos and more.
const edges = [0, 100, 250, 500, 1_000, 2_500, 5_000, 10_000, 25_000, 50_000, 100_000].map(g => g * 1000);

/** The analysis of a metal's weighed meltings; null while there are none. */
export function meltLosses(all: WeighedMelt[]): MeltLosses | null {
 const rows = all.filter(x => x.inputMg > 0);
 if (!rows.length) return null;
 const sum = (list: WeighedMelt[]) => {
  const sorted = list.map(shareOf).sort(up);
  return { sorted, count: list.length, usual: middle(sorted), average: list.reduce((t, x) => t + x.diffMg, 0) / list.reduce((t, x) => t + x.inputMg, 0) };
 };
 const { sorted, count, usual, average } = sum(rows);
 const misses: number[] = [];
 rows.slice(0, 30).forEach((x, i) => { const g = guessMelt(x.id, x.inputMg, rows.slice(i + 1)); if (g.ready) misses.push(Math.abs(g.usualMg - x.diffMg) / x.inputMg); });
 const bands: LossBand[] = [];
 edges.forEach((fromMg, i) => {
  const toMg = edges[i + 1] ?? Infinity, list = rows.filter(x => x.inputMg >= fromMg && x.inputMg < toMg);
  if (list.length) { const s = sum(list); bands.push({ fromMg, toMg, count: s.count, usual: s.usual, average: s.average }); }
 });
 return { count, usual, average, least: at(sorted, 0.9), most: at(sorted, 0.1), off: misses.length ? misses.reduce((t, x) => t + x, 0) / misses.length : null, tried: misses.length, bands };
}
