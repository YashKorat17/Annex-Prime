// What a bill that takes stock out (a sale, a purchase return, a retail bill) would take that is not there: a product's stock at a
// touch holding less than its lines take, or a line's rack holding less of it. Issuing such a bill is refused by the API ("Insufficient
// stock for …", "Rack … holds …"), so the invoice form warns line by line and lets stock or the rack be filled from there (StockShortages).
// A work that takes its products off stock is checked the same way (workShortages), by product and touch alone: it names no rack.
// Mirrors the API's applyInvoice: stock moves by net weight at the line's stock purity, with the samples of it given for purity
// (inStockMg), an imitation metal's by pieces too; a rack moves
// what it counts (rackHolds), and a precious metal's pieces on a rack are its own count, which a bill takes no more of than it holds.
import { inStockMg, invoiceSign, rackHolds, type ERPRecord, type Line } from './types';

/** One shortfall: of a product's stock at a touch (no rack), or of what a rack holds of it. lines: the bill's lines (0-based) it
 * comes from. free: the product's stock at the touch on no rack now, which can be placed on the rack without adding stock. */
export interface Shortage {
  key: string; product: ERPRecord; touchBps: number; rack?: ERPRecord; lines: number[];
  needMg: number; haveMg: number; shortMg: number; needPcs: number; havePcs: number; shortPcs: number; freeMg: number; freePcs: number;
}

/** A bill as saved and posted, whose stock goes back before the edit posts again (an issued invoice, a retail bill). */
export interface Posted { type: string; lines: Line[] }

interface Qty { mg: number; pcs: number; lines: number[] }
const add = (m: Map<string, Qty>, key: string, mg: number, pcs: number, line = -1) => {
  const q = m.get(key) ?? { mg: 0, pcs: 0, lines: [] };
  q.mg += mg; q.pcs += pcs; if (line >= 0 && !q.lines.includes(line)) q.lines.push(line);
  m.set(key, q);
};
const stockTouch = (l: Line) => l.stockTouchBps || l.touchBps;

/** The shortfalls of a work that removes its picked products' weights from stock. rows: its product rows as the form shows them (lines
 * counts them from 0); one typed by name, or a precious metal's with no touch yet, takes nothing. given: what the saved work already
 * took, by product|touch, which the API puts back before an edit takes the new weights. */
export function workShortages(rows: { productId: string; touchBps: number; weightMg: number }[], products: ERPRecord[], imitation: boolean, given: Record<string, number> = {}): Shortage[] {
  const need = new Map<string, Qty>(), out: Shortage[] = [];
  rows.forEach((r, i) => { if (r.productId && r.weightMg > 0 && (imitation || r.touchBps > 0)) add(need, `${r.productId}|${r.touchBps}`, r.weightMg, 0, i); });
  for (const [key, q] of need) {
    const [id, touch] = key.split('|'), touchBps = Number(touch), product = products.find(p => p.id === id && !p.is_delete);
    if (!product) continue; // deleted since: no stock moves
    const haveMg = (product.stocks.find(s => s.touchBps === touchBps)?.weightMg ?? 0) + (given[key] ?? 0), shortMg = q.mg - haveMg;
    if (shortMg > 0) out.push({ key, product, touchBps, lines: q.lines, needMg: q.mg, haveMg, shortMg, needPcs: 0, havePcs: 0, shortPcs: 0, freeMg: 0, freePcs: 0 });
  }
  return out;
}

/** The shortfalls of a bill of `type` with these lines. posted: the bill as saved, when an edit reverses it first. pending: stock to count
 * as gone already, by product|touch, as other documents hold it (heldOut in onhold.ts); a rack is not asked about it. */
export function stockShortages(lines: Line[], records: ERPRecord[], type: string, imitation: boolean, posted?: Posted, pending: Record<string, { mg: number; pcs: number }> = {}): Shortage[] {
  if ((invoiceSign[type] ?? 1) <= 0) return [];
  const products = new Map(records.filter(r => r.kind === 'products' && !r.is_delete).map(r => [r.id, r]));
  const racks = new Map(records.filter(r => r.kind === 'racks' && !r.is_delete).map(r => [r.id, r]));
  // What a line moves: stock by net weight (and pieces on an imitation metal); its rack by what the rack counts.
  const moves = (l: Line, out = true) => {
    const mg = inStockMg(l, l.netWeightMg || (imitation ? 0 : l.weightMg), out), pcs = imitation ? l.pieces : 0;
    const rack = l.rackId ? racks.get(l.rackId) : undefined, holds = rack ? rackHolds(rack, imitation) : undefined;
    return { mg, pcs, rack, rackMg: holds?.weight ? mg : 0, rackPcs: holds?.pieces && imitation ? l.pieces : 0 };
  };
  const need = new Map<string, Qty>(), back = new Map<string, Qty>();
  lines.forEach((l, i) => {
    if (!products.has(l.productId)) return; // typed by name, or deleted: no stock moves
    const m = moves(l), t = stockTouch(l);
    if (!t && !imitation) return; // its touch has not come yet, and the bill cannot be issued before
    add(need, `${l.productId}|${t}`, m.mg, m.pcs, i);
    if (m.rack && (m.rackMg || m.rackPcs)) add(need, `${m.rack.id}|${l.productId}|${t}`, m.rackMg, m.rackPcs, i);
  });
  if (!need.size) return [];
  // An edit reverses the bill as posted first: what it took comes back (what it brought in goes).
  const was = posted ? invoiceSign[posted.type] ?? 1 : 0;
  for (const l of posted?.lines ?? []) {
    if (!products.has(l.productId)) continue;
    const m = moves(l, was > 0), t = stockTouch(l);
    add(back, `${l.productId}|${t}`, was * m.mg, was * m.pcs);
    if (m.rack) add(back, `${m.rack.id}|${l.productId}|${t}`, was * m.rackMg, was * m.rackPcs);
  }
  const out: Shortage[] = [];
  for (const [key, q] of need) {
    const parts = key.split('|'), rack = parts.length === 3 ? racks.get(parts[0]) : undefined;
    const product = products.get(parts.at(-2)!)!, touchBps = Number(parts.at(-1));
    const stock = product.stocks.find(s => s.touchBps === touchBps), item = rack?.rackItems.find(i => i.productId === product.id && i.touchBps === touchBps);
    const held = rack ? item : stock, b = back.get(key), gone = pending[key];
    const haveMg = (held?.weightMg ?? 0) + (b?.mg ?? 0) - (gone?.mg ?? 0), havePcs = (held?.pieces ?? 0) + (b?.pcs ?? 0) - (gone?.pcs ?? 0);
    const shortMg = Math.max(0, q.mg - haveMg), shortPcs = Math.max(0, q.pcs - havePcs);
    if (!shortMg && !shortPcs) continue;
    // Stock on no rack now, as the API counts it before placing stock in hand on a rack (checkPlaced).
    const onRacks = [...racks.values()].flatMap(r => r.rackItems).filter(i => i.productId === product.id && i.touchBps === touchBps);
    const freeMg = Math.max(0, (stock?.weightMg ?? 0) - onRacks.reduce((t, i) => t + i.weightMg, 0));
    const freePcs = Math.max(0, (stock?.pieces ?? 0) - onRacks.reduce((t, i) => t + (i.pieces ?? 0), 0));
    out.push({ key, product, touchBps, rack, lines: q.lines, needMg: q.mg, haveMg, shortMg, needPcs: q.pcs, havePcs, shortPcs, freeMg, freePcs });
  }
  // The product's own stock first, then its racks, in the order of the bill's lines.
  return out.sort((a, b) => a.lines[0] - b.lines[0] || Number(!!a.rack) - Number(!!b.rack));
}
