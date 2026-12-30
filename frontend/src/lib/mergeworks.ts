// Several works of one employee made one (v2.20). The server decides (workforce.rs merge_works, which these rules mirror); the app
// works the same out first, so the button says why two works cannot be one and the window shows what they come to together.
import { isCommission, workPieces, type ERPRecord } from './types';

const milli = (paise?: number, m?: number) => m || (paise ?? 0) * 10;
const picks = (r: ERPRecord) => (r.workItems ?? []).some(i => i.productId);

/** Why these works cannot become one, '' when they can. A difference in any of these would be lost in one work, or would change what the
 * employee is owed or what is still out with them. */
export function whyNotMerge(works: ERPRecord[]): string {
 if (works.length < 2) return 'Tick another work of the same employee to merge them';
 if (works.length > 50) return 'Merge up to 50 works at a time';
 if (works.some(isCommission)) return 'A commission follows its bill or work and cannot be merged';
 if (works.some(w => w.processChargeSettled)) return 'One of these charged a customer who is settled: undo that settlement first';
 const [a, ...rest] = works;
 const differ = (f: (r: ERPRecord) => unknown) => rest.some(b => f(a) !== f(b));
 if (differ(r => r.customerId)) return 'These are works of different employees';
 if (differ(r => r.metal)) return 'These works are of different metals';
 if (differ(r => r.status === 'draft')) return 'Some of these are pending: finish them first';
 if (differ(r => r.templateId ?? '') || differ(r => r.type)) return 'These works are of different templates';
 if (differ(r => !!r.open)) return 'Some of these are not back yet: finish them first';
 if (differ(r => milli(r.ratePaise, r.rateMilli))) return 'These works have different rates: give them one rate first';
 if (differ(r => r.processId ?? '') || differ(r => r.processProductId ?? '') || differ(r => r.processCustomerId ?? '')) return 'These works are for different processes';
 if (differ(r => !!r.processOwn) || differ(r => milli(r.processGramRatePaise, r.processGramRateMilli)) || differ(r => milli(r.processPieceRatePaise, r.processPieceRateMilli))) return 'These works have different customer’s prices';
 if (differ(r => r.affiliateId ?? '') || differ(r => r.affiliateBps ?? 0)) return 'These works have different affiliate commissions';
 const taking = works.filter(picks);
 if (taking.some(r => !!r.removeStock !== !!taking[0].removeStock || !!r.stockFull !== !!taking[0].stockFull)) return 'These works take their products off stock in different ways';
 return '';
}

/** The oldest first: that one stays, with the others' figures in it. The list shows the newest first, so it is turned round before it is
 * sorted by date; works of one day go to the server in this order, and it keeps the first of them. */
export const inOrder = (works: ERPRecord[]) => [...works].reverse().sort((a, b) => a.date.localeCompare(b.date));

/** What works come to together. */
export const togetherOf = (works: ERPRecord[]) => works.reduce((t, r) => {
 t.weightMg += r.weightMg || 0; t.returnMg += r.returnMg || 0; t.netMg += r.netMg || 0; t.pieces += workPieces(r); t.amountPaise += r.amountPaise || 0; t.items += r.workItems?.length ?? 0;
 return t;
}, { weightMg: 0, returnMg: 0, netMg: 0, pieces: 0, amountPaise: 0, items: 0 });
