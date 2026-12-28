// Is a melting's weight difference like the ones before it? Every melt loses a little, and how much depends on the workshop
// and on how much went in, so no fixed limit fits: a difference is judged by the same company's other meltings of that metal.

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

const enough = 3;
const middle = (sorted: number[]) => { const h = sorted.length >> 1; return sorted.length % 2 ? sorted[h] : (sorted[h - 1] + sorted[h]) / 2; };
const up = (a: number, b: number) => a - b;

export function checkMelt(id: string, inputMg: number, diffMg: number, all: WeighedMelt[]): MeltCheck {
 const others = all.filter(x => x.id !== id && x.inputMg > 0);
 // About the same weight: from half of it to double. The newest thirty say how the workshop melts now.
 const alike = others.filter(x => x.inputMg * 2 >= inputMg && x.inputMg <= inputMg * 2);
 const similar = alike.length >= enough;
 const by = (similar ? alike : others).slice(0, 30);
 const near = [...others].sort((a, b) => Math.abs(a.inputMg - inputMg) - Math.abs(b.inputMg - inputMg)).slice(0, 5);
 const few: MeltCheck = { state: 'few', count: alike.length, similar, usualMg: 0, limitMg: 0, near };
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
 const share = judge(by.map(x => x.diffMg / x.inputMg), least);
 const usualMg = Math.round(share.usual * inputMg), limitMg = Math.round(share.low * inputMg);
 const gain = diffMg > 0 && diffMg > share.high * inputMg;
 if (similar) return { state: diffMg < limitMg ? 'high' : gain ? 'gain' : 'ok', count: by.length, similar, usualMg, limitMg, near };
 // Meltings of other weights say less: a small melt loses a larger share than a big one, and a big one more grams. So a loss
 // is called too big by them only when it is, by share and by grams both; anything less stays unanswered.
 const farMg = Math.min(limitMg, Math.round(judge(by.map(x => x.diffMg), least * inputMg).low));
 return diffMg < farMg ? { state: 'high', count: by.length, similar, usualMg: 0, limitMg: farMg, near } : gain ? { ...few, state: 'gain', count: by.length } : few;
}
