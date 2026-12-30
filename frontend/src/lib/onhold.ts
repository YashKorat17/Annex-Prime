// Products on hold (v2.20): what invoices and works saved as Pending would move once they go through. They post nothing, so the stock
// they were made for still counts as there and could be sold or given out a second time. The server works it out from those documents
// (onhold.rs) and the store keeps it (holds); wherever a product is listed or picked, OnHold shows it as a Pending tag.
import { percent, qtyLabel } from './types';

/** One pending document holding a product at one purity. out: it takes stock, or brings it in (a purchase). counts: its stock really moves
 * once it goes through; a work that leaves stock alone only says where the product is. id, code and party are blank for who may not open it. */
export interface HoldDoc { kind: 'invoices' | 'works'; id: string; code: string; date: string; party: string; touchBps: number; weightMg: number; pieces: number; out: boolean; counts: boolean }
export interface Hold { outMg: number; outPcs: number; inMg: number; inPcs: number; docs: HoldDoc[] }
export type Holds = Record<string, Hold>;

const summed = (docs: HoldDoc[]): Hold => docs.reduce((t, d) => {
 if (d.counts && d.out) { t.outMg += d.weightMg; t.outPcs += d.pieces; } else if (d.counts) { t.inMg += d.weightMg; t.inPcs += d.pieces; }
 return t;
}, { outMg: 0, outPcs: 0, inMg: 0, inPcs: 0, docs } as Hold);

/** The hold without one document, the one a form is changing; with a purity, what is held at that purity alone. Nothing left: none. */
export function holdBeside(h: Hold | undefined, except = '', touchBps?: number): Hold | undefined {
 if (!h || (!except && touchBps === undefined)) return h;
 const docs = h.docs.filter(d => (!except || d.id !== except) && (touchBps === undefined || d.touchBps === touchBps));
 return !docs.length ? undefined : docs.length === h.docs.length ? h : summed(docs);
}

/** "Pending · 12.5 g out, 4 g in"; "Pending" alone for a work that takes no stock. */
export function holdText(h: Hold): string {
 const parts = [h.outMg || h.outPcs ? `${qtyLabel(h.outMg, h.outPcs)} out` : '', h.inMg || h.inPcs ? `${qtyLabel(h.inMg, h.inPcs)} in` : ''].filter(Boolean);
 return parts.length ? `Pending · ${parts.join(', ')}` : 'Pending';
}
/** The same behind a product in a picker's list. */
export const holdHint = (h: Hold | undefined) => h ? ` · ${holdText(h).replace('Pending · ', 'pending ').replace('Pending', 'pending')}` : '';
/** What one document does to the product. */
export const holdQty = (d: HoldDoc) => `${qtyLabel(d.weightMg, d.pieces)}${d.touchBps ? ` at ${percent(d.touchBps)}` : ''} ${d.out ? 'out' : 'in'}`;

/** What the pending documents beside `except` take out, by product|purity, as stockcheck.ts counts stock. */
export function heldOut(holds: Holds, products: Iterable<string>, except = ''): Record<string, { mg: number; pcs: number; codes: string[] }> {
 const out: Record<string, { mg: number; pcs: number; codes: string[] }> = {};
 for (const id of new Set(products)) for (const d of holds[id]?.docs ?? []) {
  if (!d.out || !d.counts || (except && d.id === except)) continue;
  const h = out[`${id}|${d.touchBps}`] ??= { mg: 0, pcs: 0, codes: [] };
  h.mg += d.weightMg; h.pcs += d.pieces; if (d.code && !h.codes.includes(d.code)) h.codes.push(d.code);
 }
 return out;
}
