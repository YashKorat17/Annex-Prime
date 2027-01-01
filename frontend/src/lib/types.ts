import type { Block as SellBlock, Variant as SellVariant } from './sell/types';
import type { LogoFit } from './logofit';
import type { PrintAccent } from './accents';
import type { WorkJob } from './listpages.svelte';
export type Kind = 'customers' | 'products' | 'racks' | 'invoices' | 'retail' | 'estimates' | 'payments' | 'orders' | 'expenses' | 'commodities' | 'employees' | 'works' | 'wages';
// Weights are integer milligrams, money integer paise; touch, wastage and tax are hundredths of a percent (9160 = 91.6%).
// A line's bag rows are a number of bags of one bag weight; bag count and bag weight are their totals.
// Net weight = weight − bag weight. Rate is labour per kg of net weight, or per piece when rateType is 'piece'.
// A line's optional rack: issuing takes the net weight off it (stock out) or stores it there (stock in).
// With Tax bills (rateType 'qty'): amount = net × rate per gram, with the line's own HSN and GST. Retail (rateType 'retail'):
// rate of the quantity per gram = fine rate × (touch + wastage), and amount = net × that rate + net × labour per gram (ratePaise). Neither carries fine.
export interface Bag { count: number; bagWeightMg: number }
// A sample of a line given to a place to find its purity (touch.svelte.ts, the API's touch.rs). before: its weight came off what the bill
// charges too (Before Remove); else the bill keeps its weight and only stock is less by it (After Remove). touchBps: what the place found;
// done: the day it answered, blank while it is waited for (done with no touch: closed without one). wasBps, wasStockBps, wasPlusBps: the
// line's touch before, what stock kept it at when that was another, and its points for stock. name: what the sample is called where that is
// not its product's name. stockOnly: what it finds is for stock alone, and the invoice keeps the purity the customer gave.
export interface TouchTest { id: string; placeId: string; name?: string; weightMg: number; before?: boolean; given: string; note?: string; images?: string[]; touchBps?: number; done?: string; wasBps?: number; wasStockBps?: number; wasPlusBps?: number; stockOnly?: boolean }
// stockTouchBps: the touch the stock moves at when it differs from the billed touch: bought at 50, stored at 50.50; sold at 51, taken from 50.50.
// discountPaise: the line's share of the bill's discount; tax falls on what is left.
export interface Line { productId: string; description: string; hsn: string; metal: string; touchBps: number; weightMg: number; bags: Bag[]; bagCount: number; bagWeightMg: number; netWeightMg: number; wastageBps: number; fineMg: number; rateType: 'weight'|'piece'|'qty'|'retail'; pieces: number; ratePaise: number; rateMilli?: number; taxBps: number; amountPaise: number; taxPaise: number; rackId: string; rackName: string; stockTouchBps?: number; fineRatePaise?: number; fineRateMilli?: number; discountPaise?: number;
 // Retail lines: how the rate counts: '' labour a gram on the metal's value, 'pc' labour a piece on it, 'fixed' a fixed price a piece.
 retailUnit?: RetailUnit;
 // Orders only: the name the party reads for the product (blank: its own) and a comment for them, on the order and its slip;
 // precious metals: the touch range asked for, touchBps up to touchToBps (none: touchBps exactly; fine goes by touchBps); and the
 // low stock rows it was ordered for (range group ids, 'own' for the product's own minimum), the only rows it tags Ordered.
 label?: string; note?: string; touchToBps?: number; lowFor?: string[];
 // The product label the line was scanned from (scan.ts labelCode *N): one label goes on a bill once.
 // tags holds multiple picked labels; rangeId and rangeRemoveCount remove labels by weight range when not scanned.
 tag?: string; tags?: string[]; rangeId?: string; rangeRemoveCount?: number;
 // Invoices: the line's samples given for purity; and, on goods that come in, how far above or below it stock is to keep them, kept
 // apart only while the purity is not known (pointsOf, touch.svelte.ts).
 tests?: TouchTest[]; stockPlusBps?: number }
export interface Comment { id: string; text: string; by: string; at: string }
// A product's retail price (backend records.rs): wastage on the touch, and a rate by the gram ('', labour on the metal's
// value), by the piece ('pc', labour a piece on it) or a fixed price a piece ('fixed', no metal value); variants have their own.
export type RetailUnit = '' | 'pc' | 'fixed';
export const retailUnits: [RetailUnit, string][] = [['', '₹ a gram'], ['pc', '₹ a piece'], ['fixed', 'Fixed price a piece']];
export interface RetailVariant { id: string; name: string; wastageBps: number; ratePaise: number; rateMilli?: number; unit: RetailUnit; weightMg: number }
export interface RetailPrice { wastageBps: number; ratePaise: number; rateMilli?: number; unit: RetailUnit; variants: RetailVariant[] }
// How a product shows to buyers on shopping links (the API's ProductSell): noLinks keeps it off every link (they show it unless so);
// blocks and variants are the description and prices a link shows.
export interface ProductSell { noLinks?: boolean; piecePaise?: number; blocks?: SellBlock[]; variants?: SellVariant[]; photos?: Record<string, string> }
// addedAt: when weight last came in; bills suggest the latest touch first. An imitation metal's product has one line at touch 0
// holding weight and pieces; precious metals hold no pieces.
// unfinished: stock at that touch still being made; it stays off bills and racks until marked finished.
export interface Stock { touchBps: number; weightMg: number; pieces?: number; addedAt?: string; unfinished?: boolean }
export interface RackItem extends Omit<Stock,'addedAt'> { productId: string; productName: string }
// One edit for many products: fields left out stay as they are.
// group is the product or rack group; blank takes them out of their group. Racks take only this.
export type BulkEdit = { ids: string[]; public?: boolean; category?: string; group?: string; hsn?: string; taxBps?: number; saleRatePaise?: number; purchaseRatePaise?: number; saleWastageBps?: number; purchaseWastageBps?: number; minStockMg?: number; profitSaleRatePaise?: number; profitPurchaseRatePaise?: number; profitSaleWastageBps?: number; profitPurchaseWastageBps?: number };
// A range group (Products → Range groups): a named touch range of one metal, such as Chain 50–60, holding the products
// chosen for it. Many may share a range under other names; each counts only its own products' stock lines with a touch
// in its range, so stock bought or added at a touch lands in the groups of that product whose range holds it. Low at its
// minimum or less (0: no alert). Kept on the company (Company.rangeGroups); they replaced the products' own stock groups.
// minStockMg: the minimum for each product in the group; productMins: a product's own, in place of it. Mirrors the API's RangeGroup.
// maxTouchBps 0: no range of its own, so its parent's, else every touch (a plain group such as Chain; the only kind a metal without
// touch has). parent: the group it sits in (none: the top), so groups nest, Chain / Rope 50–60.
export interface RangeGroup { id: string; name: string; metal: Metal; parent?: string; minTouchBps: number; maxTouchBps: number; minStockMg: number; productIds?: string[] | null; productMins?: Record<string, number> | null }
export type RangeType = 'weight_to_sizes' | 'size_to_weights';
export const rangeTypeLabels: Record<RangeType, string> = { weight_to_sizes: 'Weight → Sizes', size_to_weights: 'Size → Weights' };
export interface WeightRange { id: string; name?: string; minMg: number; maxMg: number; size?: string; sizes?: string[] }
export interface ProductLabel { id: string; productId: string; rackId?: string; batchId?: string; tag: string; rangeId?: string; touchBps?: number; grossMg?: number; bagMg?: number; netMg: number; size?: string; by?: string; createdAt: string }
export interface LabelBatch { id: string; productId: string; touchBps: number; name: string; rackId?: string; rackName?: string; notFinished?: boolean; labelCount: number; totalNetMg: number; by?: string; createdAt: string }
export interface LabelRangeCount { pieces: number; netMg: number }
export interface ProductLabelSummary { productId: string; total: LabelRangeCount; ranges: Record<string, LabelRangeCount> }
/** A photo or document kept with an order; a photo is an image of the same ID (imageSrc). */
export interface OrderFile { id: string; name: string; type: string; size: number; by?: string; at: string }
/** A work merged into another (v2.20), as it was then. */
export interface MergedWork { id: string; code: string; date: string; weightMg: number; returnMg?: number; netMg?: number; pieces?: number; amountPaise: number }
export interface ERPRecord {
 id: string; kind: Kind; code: string; name: string; businessName: string; email: string; phones: string[]; address: string; city: string; state: string; gstin: string;
 // A customer's AnnexOne username; it or their GSTIN sends them their invoices, a GSTIN only to the company confirmed in aesOk.
 // aesTo and aesName: the company an invoice reached.
 username: string;
 // An order's photos and documents (orderfiles.ts).
 files?: OrderFile[];
 // Retail bills (their own table, kind retail): the payments taken on the bill. Its buyer is on the bill: name, businessName, phones, city.
 pays?: RetailPay[];
 // Customers: who they are to the business; blank is both (saved before). Sales take customers and both, purchases vendors and both.
 partyType?: PartyType; aesOk?: string; aesNo?: string; aesTo?: string; aesName?: string; aesAdded?: string; aesConverted?: string; aesFrom?: string; aesAccept?: AesAcceptance;
 // A new invoice made from an order (Convert to invoice, OrderConvert): sent, never stored; invoiced lines leave the order.
 fromOrder?: string;
 fromOrderLines?: number[];
 openingFineGoldMg: number; openingFineSilverMg: number; openingPaise: number; creditLimitPaise: number; debitLimitPaise: number;
 // Customers: the fine they may owe you (credit) and you may hold for them (debit), by metal name; a metal without one has no limit.
 creditFineMg?: Record<string, number>; debitFineMg?: Record<string, number>;
 closingPaise: number; closingFineGoldMg: number; closingFineSilverMg: number;
 // group: a product's group such as Chain, or a rack's group; those sharing the name form it. "Shop / Front Counter" is a group inside a group.
 category: string; group: string; metal: string; metals?: string[]; purity: string; hsn: string; qrCode: string; images: string[];
 saleRatePaise: number; purchaseRatePaise: number; saleWastageBps: number; purchaseWastageBps: number; minStockMg: number; stocks: Stock[]; rackItems: RackItem[];
 // Products: the rates and wastages Statistics counts profit with, for that count alone: they never change
 // the product's own above, nor what bills fill in. Blank: the product's own, else the metal's default.
 profitSaleRatePaise?: number; profitPurchaseRatePaise?: number; profitSaleWastageBps?: number; profitPurchaseWastageBps?: number;
 // Racks: what the rack counts (blank: the metal's way, see rackQtyOf); a box is sold whole by scanning it on a bill and removed once a sale empties it (soldIn: that bill).
 rackQty?: ''|RackQty; box?: boolean; boxWeightMg?: number; soldIn?: string;
 // Racks: a temporary rack holds overflow stock that refills the others; fills are a normal rack's refill marks (the most it
 // held of each product line since it was last full), so mark − now is what a temporary rack can refill (Rust records_ext.rs).
 payState?: string; credit?: CreditScore; racksHeld?: { rack: { id: string; name: string; code: string }; weightMg: number; pieces: number }[]; clearMg?: number; temp?: boolean; fills?: { productId: string; touchBps: number; weightMg: number; pieces: number }[];
 // Orders: the invoices that took their lines (Convert to invoice, a part at a time or all at once).
 invoiceIds?: string[];
 // A metal stock check (direction 'check') holds what was weighed in weightMg and the computer's stock that day in bookMg.
 // Products: how they show on shopping links (records.rs): a description and variants.
 sell?: ProductSell;
 // Products: how they sell on retail bills (Retail price).
 retail?: RetailPrice;
 // Products: informational weight ranges for grouping generated barcode pieces by net weight and size.
 rangeType?: RangeType;
 weightRanges?: WeightRange[];
 minTouchBps: number; maxTouchBps: number; weightMg: number; bookMg: number; ratePaise: number; amountPaise: number; paidPaise: number; taxBps: number;
 // Products: taxed by price on bills (GST setup's slab by price), not by taxBps.
 taxByPrice?: boolean;
 customerId: string; customerName: string; invoiceId: string; paymentId: string; convertedId: string; webOrderId?: string; method: string; status: string;
 // noTax: a without-tax invoice; igst: the party was in another state when the bill was saved. A payment's parts are rows of cash, fine and
 // fine cut; amountPaise (cash, its methods in method), fineMg and cutFineMg / cutPaise hold their totals, and ratePaise the fine cut rate when every row shares it.
 // discountPaise: a retail invoice's discount, off before tax. cash and returnPaise: a payment's cash counter, the notes taken and the change given back.
 type: string; noTax: boolean; igst: boolean; discountPaise: number; direction: string; parts: PayPart[]; cash?: NoteCount[]; returnPaise?: number; fineMg: number; cutFineMg: number; cutPaise: number; comments: Comment[];
 // rev: a tag that changes with every save (the API sends no save times); is_delete is only ever set here, on a record just deleted.
 date: string; dueDate: string; notes: string; lines: Line[]; rev?: string; is_delete?: boolean;
 // Invoices: how many samples of its lines were given for purity, and how many are waited for; afterTouch: a Pending invoice that is
 // confirmed by itself once the last of them has its purity (Save after purity).
 touchTests?: number; touchWait?: number; afterTouch?: boolean;
 // part: a cut row, only the fields a page shows of a record beside its own (the server's related.rs); it is never saved.
 part?: boolean;
 // On rows of the list pages (listpages.svelte.ts): when a rack or a work was made, in milliseconds, as the ticked ones stand in the
 // list's order; refill: a temporary rack can refill this rack; job: what a work is for.
 madeAt?: number; refill?: boolean; job?: WorkJob;
 // Works: the weight that came back and weight − return weight. The employee of a work or work payment is in customerId and customerName; a work's type is in type
 // and the company template it was entered from in templateId. A pieces work has pieceRows; any work may have workItems (the products the employee took,
 // picked from products or typed by name); a difference work keeps weight − return in fineMg. removeStock: the work took its picked products' weights off
 // stock; stockFull: their whole weights (since v1.83), where an older work took weight − return of a row with a return weight. open: unfinished, what it is paid on not filled in yet (see workOpen); doneDate: the day it came back (blank while unfinished, or entered finished).
 // Employees: templateIds, the templates they work on (none: all of them).
 returnMg?: number; netMg?: number; templateId?: string; templateIds?: string[]; pieceRows?: WorkPiece[]; workItems?: WorkItem[]; removeStock?: boolean; stockFull?: boolean; open?: boolean; doneDate?: string;
 // pending: asks the API to keep a work as Pending (Save as pending); it is never sent back, the work's status draft says it.
 pending?: boolean;
 // Works: the works merged into this one, itself as it was among them.
 merged?: MergedWork[];
 // Employees: an affiliate partner (employeeType 'affiliate') earns commission on the bills and works that name them: affInvoiceBps of a
 // bill's value before tax unless the bill sets its own, and per work template a percent of the work's amount or a fixed amount (affWorks).
 // Bills (invoices, retail) and works: the partner (affiliateId), the percent (affiliateBps) and the commission the API worked out
 // (affiliatePaise, negative on a sales return). The commission is the partner's own work entry (type 'commission', affiliateSource its
 // bill or work), which follows its source: it is never edited by hand. Mirrors the API's record_ops.rs.
 employeeType?: ''|'affiliate'|'self'; affInvoiceBps?: number; affWorks?: AffRule[];
 // Orders: remind on the due date in Annex Reminder; the order keeps that reminder in step (reminders.rs).
 remind?: boolean; affiliateId?: string; affiliateBps?: number; affiliatePaise?: number; affiliateSource?: string; reminderId?: string;
 // Works: the product step the work does and its product; markDone (sent only) finishes the step, or leaves it in process for another work.
 // An edit without markDone leaves the step as it is: a role that cannot read products sends none.
 // Products: their steps (see Process), changed only through the process calls and by works.
 processId?: string; processProductId?: string; processCustomerId?: string; processCustomerAmountPaise?: number; processChargeSettled?: string; markDone?: boolean; processes?: Process[];
 // Works: processOwn, the work's own prices for its step's customer, picked in the price window on saving it (ProcessPrices), in place of
 // the step's customer rate: each piece row's customerRatePaise, a rate a gram of net weight, and on a work with no piece rows pieces × a
 // rate typed there. See ownPaise.
 processOwn?: boolean; processGramRatePaise?: number; processGramRateMilli?: number; processPieces?: number; processPieceRatePaise?: number; processPieceRateMilli?: number; rateMilli?: number;
 // Customers and employees: fine in the metals the company added, by name (Gold and Silver have their own fields).
 openingFine?: Record<string,number>; closingFine?: Record<string,number>;
 // Customers: the amount in each metal, by name (openingPaise and closingPaise are their sum), since one metal's bills never show in another.
 openingAmounts?: Record<string,number>; closingAmounts?: Record<string,number>;
 // Products: cost estimates (versions), saved only through saveMarginers.
 marginers?: Marginer[];
 // Employees: cost estimates of their work (employee cost estimator), saved only through PUT /records/employees/:id/costs.
 employeeCosts?: EmployeeCost[];
 // Issued invoices and payments: the party's balance (₹, and fine in the record's metal) just before and after posting, and when.
 balance?: { beforePaise: number; beforeFineMg: number; afterPaise: number; afterFineMg: number; at?: string };
 // Sent with an edit, never returned. Product form: stock changes as signed weights per touch, with their reason.
 // Rack form: keepStock leaves product stock alone; rev (above) is the rack the form opened, so a change meanwhile is refused.
 stockMoves?: Stock[]; stockReason?: string; keepStock?: boolean;
}
// A closed account: the balances it started from and carried forward, as opening, and how many documents it closed. type: the party's kind.
// API rows leave out empty fields; normalizeSettlement gives the missing figures their zeros.
export type Settlement = Pick<ERPRecord,'id'|'code'|'date'|'customerId'|'customerName'|'openingPaise'|'openingFineGoldMg'|'openingFineSilverMg'|'closingPaise'|'closingFineGoldMg'|'closingFineSilverMg'|'openingFine'|'closingFine'|'openingAmounts'|'closingAmounts'> & { type: 'customers'|'employees'; settledDocs: number };
// What settling closes, by the kind of party. Mirrors the API's settleKinds.
export const normalizeSettlement = (s: Settlement): Settlement => ({ ...s, customerName: s.customerName ?? '', openingPaise: s.openingPaise ?? 0, openingFineGoldMg: s.openingFineGoldMg ?? 0, openingFineSilverMg: s.openingFineSilverMg ?? 0, closingPaise: s.closingPaise ?? 0, closingFineGoldMg: s.closingFineGoldMg ?? 0, closingFineSilverMg: s.closingFineSilverMg ?? 0, settledDocs: s.settledDocs ?? 0 });
export const settleKinds: Partial<Record<Kind,Kind[]>> = { customers:['invoices','payments'], employees:['works','wages'] };
export const canSettle = (role: string, kind: Kind) => !!settleKinds[kind] && [kind, ...settleKinds[kind]!].every(k => canWrite(role, k));
// A work type: how a work is worked out. fields are what its form asks for and its tables show, in order; worked ones come from price;
// need ones must be filled. Mirrors the API's workTypes. A company names its own templates (Company.workTemplates), each on one type
// (Wax on pieces × rate and net weight × rate at once, Diamond Sitting on pieces × rate…); employees link to theirs.
// Every type takes many products (workItems). "multi" (net weight × rate, many products) was a type until 2026-11-14: its works and templates
// are net weight × rate now (the API moves them at start-up; legacyType reads one still saved that way).
export type WorkType = 'weight'|'piece'|'both'|'diff';
export const legacyType = (t: string) => t === 'multi' ? 'weight' : t;
// The types whose works keep rows of pieces × rate.
export const hasPieces = (t: string) => t === 'piece' || t === 'both';
// A work is unfinished while what it is paid on is not filled in: its net weight (net weight × rate), its pieces (pieces × rate), either (both), its
// return weight (difference). It shows at the top of Works with the days it should take until then. Mirrors the API's workOpen; saved works carry open.
export const workOpen = (type: string, w: { netMg?: number; returnMg?: number; pieceRows?: { pieces: number }[] }) => {
 const pcs = (w.pieceRows ?? []).reduce((s, p) => s + p.pieces, 0), t = legacyType(type);
 return t === 'weight' ? !w.netMg : t === 'piece' ? !pcs : t === 'both' ? !w.netMg || !pcs : t === 'diff' ? !w.returnMg : false;
};
// customerRatePaise: what the process's customer pays a piece of this row, when the work has its own prices (processOwn).
// A work payment's weight in words: what was given, its worth at a rate a gram (cutPaise, part of amountPaise), and whether it was
// fine, which came off the employee's weight balance (fineMg). Entries from before weights were kept have the fine alone.
export const wageWeight = (r: Pick<ERPRecord,'weightMg'|'fineMg'|'ratePaise'|'cutPaise'>) => r.weightMg || r.fineMg || 0;
export const wageNote = (r: Pick<ERPRecord,'weightMg'|'fineMg'|'ratePaise'|'cutPaise'>, weight: (mg: number) => string = grams, rupees: (paise: number) => string = money, rate = rupees) =>
 wageWeight(r) ? `${weight(wageWeight(r))}${r.fineMg ? ' fine' : ''}${r.ratePaise ? ` × ${rate(r.ratePaise)} = ${rupees(r.cutPaise || 0)}` : ''}` : '';
export interface WorkPiece { name: string; pieces: number; ratePaise: number; rateMilli?: number; amountPaise: number; customerRatePaise?: number; customerRateMilli?: number }
// productId: the product picked; blank on a product typed by name that is not in products, which never moves stock.
export interface WorkItem { productId?: string; name: string; weightMg: number; returnMg?: number; hasReturn?: boolean; reason?: string; touchBps: number }
// days: how long its works take to come back until finished works teach better (blank: defaultWorkDays).
export interface WorkTemplate { id: string; name: string; type: WorkType; days?: number }
export const defaultWorkDays = 3;
// An affiliate partner's commission on the works of one template: a percent of the work's amount (mode pct, value in hundredths of a
// percent) or a fixed amount for each work (mode amt, value in paise).
export interface AffRule { templateId: string; mode: 'pct'|'amt'; value: number }
export const isAffiliate = (r?: Pick<ERPRecord,'kind'|'employeeType'>) => r?.kind === 'employees' && r.employeeType === 'affiliate';
export const isSelfEmployee = (r?: Pick<ERPRecord,'kind'|'employeeType'>) => r?.kind === 'employees' && r.employeeType === 'self';
// A partner's commission entry follows its bill or work; it is never edited or deleted by hand.
export const commissionType = 'commission';
export const isCommission = (r: Pick<ERPRecord,'kind'|'type'>) => r.kind === 'works' && r.type === commissionType;
// What a partner earns on a work of a template, in words: 2.5% of the amount, or ₹50 a work.
export const affRuleLabel = (rule?: AffRule) => !rule ? '' : rule.mode === 'amt' ? `${money(rule.value)} a work` : `${percent(rule.value)} of the amount`;
export type WorkKey = 'date'|'name'|'weightMg'|'returnMg'|'netMg'|'diffMg'|'ratePaise'|'fineMg'|'amountPaise'|'pieceRows'|'workItems'|'notes';
export interface WorkField { key:WorkKey; label:string; type:'date'|'text'|'grams'|'rupees'|'pieces'|'items'|'comment'; unit?:string; worked?:boolean; need?:boolean }
export type WorkInput = Pick<ERPRecord,'weightMg'|'returnMg'|'netMg'|'ratePaise'|'rateMilli'> & { pieceRows: Pick<WorkPiece,'pieces'|'ratePaise'|'rateMilli'>[] };
export type WorkOut = { weightMg: number; netMg: number; diffMg: number; fineMg: number; amountPaise: number };
export interface WorkTypeDef { label:string; fields:WorkField[]; price:(w:WorkInput,metal?:string)=>WorkOut }
// Net weight is typed: the return weight after what was taken off it (the weight, when nothing came back); left blank, the work is unfinished.
// The difference is weight − return weight. Products (workItems) come on every type, right after the name.
const diffOf = (weightMg: number, w: Pick<WorkInput,'returnMg'>) => weightMg - (w.returnMg ?? 0);
const wf = { date:{key:'date',label:'Date',type:'date'}, name:{key:'name',label:'Name',type:'text'}, weight:{key:'weightMg',label:'Weight',type:'grams',unit:'g'}, ret:{key:'returnMg',label:'Return weight',type:'grams',unit:'g'},
 net:{key:'netMg',label:'Net weight',type:'grams',unit:'g'}, diff:{key:'diffMg',label:'Difference (weight − return)',type:'grams',unit:'g',worked:true}, rate:{key:'ratePaise',label:'Rate',type:'rupees',unit:'₹ / g'}, amount:{key:'amountPaise',label:'Amount',type:'rupees',worked:true}, comment:{key:'notes',label:'Comment',type:'comment'}, items:{key:'workItems',label:'Products',type:'items'} } satisfies Record<string,WorkField>;
const perGram = (mg: number, ratePaise: number, rateMilli = 0) => Math.round(mg * rateMilliOf(ratePaise, rateMilli) / 10000);
const perPiece = (pieces: number, ratePaise: number, rateMilli = 0) => Math.round(pieces * rateMilliOf(ratePaise, rateMilli) / 10);
const worked = (w: WorkInput, o: Partial<WorkOut>): WorkOut => ({ weightMg:w.weightMg, netMg:w.netMg??0, diffMg:diffOf(w.weightMg,w), fineMg:0, amountPaise:0, ...o });
export const workTypes: Record<WorkType,WorkTypeDef> = {
 weight: { label:'Net weight × rate', fields:[wf.date,wf.name,wf.items,{...wf.weight,need:true},wf.ret,wf.net,wf.diff,wf.rate,wf.amount,wf.comment],
  price:(w,metal)=>worked(w,{amountPaise:perGram(roundFine(w.netMg??0,gramFineStep(metal)),w.ratePaise,w.rateMilli)}) },
 piece: { label:'Pieces × rate', fields:[wf.date,wf.name,wf.items,wf.weight,wf.ret,wf.net,wf.diff,{key:'pieceRows',label:'Pieces × rate',type:'pieces'},wf.amount,wf.comment],
  price:w=>worked(w,{amountPaise:w.pieceRows.reduce((s,p)=>s+perPiece(p.pieces,p.ratePaise,p.rateMilli),0)}) },
 // Both at once: the pieces made and the weight (Wax). amount = Σ pieces × rate + net weight × rate per gram.
 both: { label:'Pieces × rate + net weight × rate', fields:[wf.date,wf.name,wf.items,{...wf.weight,need:true},wf.ret,wf.net,wf.diff,{key:'pieceRows',label:'Pieces × rate',type:'pieces'},wf.rate,wf.amount,wf.comment],
  price:(w,metal)=>worked(w,{amountPaise:w.pieceRows.reduce((s,p)=>s+perPiece(p.pieces,p.ratePaise,p.rateMilli),0)+perGram(roundFine(w.netMg??0,gramFineStep(metal)),w.ratePaise,w.rateMilli)}) },
 diff: { label:'Difference + rate', fields:[wf.date,wf.name,wf.items,{...wf.weight,need:true},wf.ret,wf.rate,{key:'fineMg',label:'Fine (weight − return)',type:'grams',unit:'g',worked:true},{...wf.amount,label:'Amount (weight × rate)'},wf.comment],
  price:(w,metal)=>worked(w,{netMg:0,diffMg:0,fineMg:w.returnMg?roundFine(w.weightMg-w.returnMg,fineStep(metal)):0,amountPaise:perGram(roundFine(w.weightMg,gramFineStep(metal)),w.ratePaise,w.rateMilli)}) },
};
// An affiliate partner's commission entries are works of their own kind: a group of their own in work tables and statements.
export const commissionWork: WorkTypeDef = { label:'Affiliate commission', fields:[wf.date,{...wf.name,label:'Commission on'},wf.amount], price:w=>worked(w,{}) };
// Every group work tables and statements show: the work types, then commissions.
export const workGroups = (): [string, WorkTypeDef][] => [...Object.entries(workTypes), [commissionType, commissionWork]];
export const workTypeOf = (r: Pick<ERPRecord,'type'>) => r.type === commissionType ? commissionWork : workTypes[legacyType(r.type) as WorkType];
// Annex Enterprise's works as templates, added together from Work templates: Wax by pieces × rate and weight × rate at once; Diamond
// Sitting, Tree Work, Nachak Cutting and Filing & Buff by pieces × rate; Melting, Gold Plating and Solder by net weight × rate.
export const enterpriseWorks: { name: string; type: WorkType }[] = [
 { name:'Wax', type:'both' }, { name:'Diamond Sitting', type:'piece' }, { name:'Tree Work', type:'piece' }, { name:'Melting', type:'weight' }, { name:'Nachak Cutting', type:'piece' },
 { name:'Filing & Buff', type:'piece' }, { name:'Gold Plating', type:'weight' }, { name:'Solder', type:'weight' }, { name:'Other Work', type:'piece' },
];
// A work's template name for lists, while that template exists; else its type.
export const workLabel = (r: ERPRecord, c: Company) => isCommission(r) ? 'Affiliate commission' : c.workTemplates?.find(t => t.id === r.templateId)?.name ?? workTypeOf(r)?.label ?? r.type;
// One figure of a saved work entry; the difference is worked out, as it is not stored.
export const workValue = (r: ERPRecord, key: WorkKey) => key === 'diffMg' ? diffOf(r.weightMg, r) : r[key];
// How a work's dates, weights and amounts read: the screen's formats, or a PDF's or slip's.
// rate: a rate by weight, where it reads another way than an amount (a kg's names its unit). rupees: an amount, or a rate with its thousandths,
// which reads whole to its third decimal (moneyRate).
export type WorkShow = { date:(v:string)=>string; grams:(mg:number)=>string; rupees:(paise:number,milli?:number)=>string; rate?:(paise:number,milli?:number)=>string };
// The pieces a work made, over all its rows.
export const workPieces = (r: Pick<ERPRecord,'pieceRows'>) => (r.pieceRows ?? []).reduce((s, p) => s + p.pieces, 0);
// One field of a work entry as text, in the screen's or the PDF's formats.
export const workCell = (r: ERPRecord, f: WorkField, show: WorkShow) =>
 f.type==='text'||f.type==='comment' ? String(workValue(r,f.key)??'') : f.type==='date' ? show.date(String(workValue(r,f.key)??''))
 : f.type==='pieces' ? (r.pieceRows??[]).map(p=>`${p.name?`${p.name} `:''}${p.pieces} × ${show.rupees(p.ratePaise,p.rateMilli)}`).join(' + ')
 : f.type==='items' ? (r.workItems??[]).map(p=>`${p.name} ${show.grams(p.weightMg)}${p.hasReturn?` → ret ${show.grams(p.returnMg??0)} (diff ${show.grams(p.weightMg-(p.returnMg??0))}${p.reason?`: ${p.reason}`:''})`:''}${p.touchBps?` @ ${percent(p.touchBps)}`:''}`).join(' · ')
 : f.key==='ratePaise' ? (show.rate??show.rupees)(r.ratePaise??0,r.rateMilli)
 : show[f.type](Number(workValue(r,f.key)??0));
// A work entry's figures in one line, for lists, statements and slips holding several types. Its products are left out (a work can
// hold many, one line each; they show on the work's own page), and so are figures that are nil (no return weight, no rate yet).
export const workDetail = (r: ERPRecord, show: WorkShow = { date:dateLabel, grams, rupees:moneyRate }) => (workTypeOf(r)?.fields??[])
 .filter(f=>!['date','name','amountPaise','notes','workItems'].includes(f.key) && !((f.type==='grams'||f.type==='rupees') && !(f.key==='ratePaise'?rateMilliOf(r.ratePaise,r.rateMilli):Number(workValue(r,f.key)))))
 .map(f=>[f.label,workCell(r,f,show)]).filter(([,v])=>v).map(([l,v])=>`${l} ${v}`).join(' · ');
// The templates offered on an employee's work: the ones linked to them, else all.
export const employeeTemplates = (c: Company, employee?: ERPRecord) => { const all = c.workTemplates ?? [], own = all.filter(t => employee?.templateIds?.includes(t.id)); return own.length ? own : all; };
// Processes, as in Annex Enterprise: the company's catalogue of making steps (each optionally on a work template, with usual rates), and a
// product's steps in order, each pending, in process or done, each optionally made for a customer at the customer's rate (Enterprise's
// jobs) or for the company itself (selfCustomer), and given to an employee at the employee's rate: the difference is the company's profit
// (customer pays ₹0.12, employee gets ₹0.10, the company keeps ₹0.02). A work naming a step (processId) finishes it, or leaves it in process
// when markDone is false, and makes its employee the step's. Mirrors the API's process.rs.
// Rates are in the unit of the template's work type (rateBasis): ratePaise a gram (or the whole step on no template), pieceRatePaise a
// piece; employee… the same for the employee. A step is given to a group of employees (employeeIds; employeeId: one, saved before groups).
export interface ProcessType { id: string; name: string; templateId: string; ratePaise: number; rateMilli?: number; employeeRatePaise?: number; employeeRateMilli?: number; pieceRatePaise?: number; pieceRateMilli?: number; employeePieceRatePaise?: number; employeePieceRateMilli?: number }
export type ProcessStatus = 'pending'|'in-process'|'done';
export interface Process { id: string; code: string; processName?: string; name: string; templateId?: string; customerId?: string; ratePaise?: number; rateMilli?: number; pieceRatePaise?: number; pieceRateMilli?: number; status: ProcessStatus; employeeId?: string; employeeIds?: string[]; employeeRatePaise?: number; employeeRateMilli?: number; employeePieceRatePaise?: number; employeePieceRateMilli?: number; workId?: string; createdAt?: string; completedAt?: string }
// A step to add, or with id one to change (a job's save): its process type's name; a template or rate left out comes from the process type.
export type ProcessStep = { id?: string; processName?: string; name: string; templateId?: string; customerId?: string; ratePaise?: number; rateMilli?: number; pieceRatePaise?: number; pieceRateMilli?: number; employeeIds?: string[]; employeeRatePaise?: number; employeeRateMilli?: number; employeePieceRatePaise?: number; employeePieceRateMilli?: number };
// A step's group: the employees it is given to.
export const stepEmployees = (p: Pick<Process,'employeeId'|'employeeIds'>) => p.employeeIds?.length ? p.employeeIds : p.employeeId ? [p.employeeId] : [];
// What a step's rates are per, from its work template's type: a gram of net weight (the weight on a difference work) for every type but
// pieces, a piece for pieces and both (Wax); on no template (or a removed one) the rates are for the whole step. Mirrors the API's rateBasis.
export interface RateBasis { grams: boolean; pieces: boolean }
export const rateBasis = (c: Company, p: Pick<Process,'templateId'>): RateBasis => { const t = processTemplate(c, p)?.type; return { grams: !!t && t !== 'piece', pieces: !!t && hasPieces(t) }; };
export const flatRate = (b: RateBasis) => !b.grams && !b.pieces;
// A step's rates for its customer: a gram (or the whole step) and a piece, each in paise, and in thousandths of a rupee when it has a third
// decimal (rateMilliOf). One under half a paisa (₹4 a kg is ₹0.004 a gram) has thousandths alone.
export type StepRates = Pick<Process, 'ratePaise'|'rateMilli'|'pieceRatePaise'|'pieceRateMilli'>;
export const hasRates = (p: StepRates) => !!(p.ratePaise || p.rateMilli || p.pieceRatePaise || p.pieceRateMilli);
// They as a step's dialogs type them, in rupees (none: a blank box), and back as a step is sent. 0 thousandths say there is no third decimal.
export const typedRates = (p: StepRates) => ({ price: rateRupees(p.ratePaise, p.rateMilli) || undefined, piece: rateRupees(p.pieceRatePaise, p.pieceRateMilli) || undefined });
export const sentRates = (price?: number, piece?: number) => { const a = rateSplit(price), b = rateSplit(piece); return { ratePaise: a.paise, rateMilli: a.milli, pieceRatePaise: b.paise, pieceRateMilli: b.milli }; };
// A step's rates in words: "₹0.12 / g", "₹5 / piece", both, or the step's price, which is an amount and so in whole paise.
export const rateText = (b: RateBasis, p: StepRates) => flatRate(b) ? money(p.ratePaise ?? 0) : [b.grams ? `${moneyRate(p.ratePaise, p.rateMilli)} / g` : '', b.pieces ? `${moneyRate(p.pieceRatePaise, p.pieceRateMilli)} / pc` : ''].filter(Boolean).join(' + ');
// What a work did, that a step's rates are per: its net weight (its weight on a difference work) and its pieces.
export const workUnits = (w: Pick<ERPRecord,'type'|'netMg'|'weightMg'|'pieceRows'>) => ({ mg: w.type === 'diff' ? w.weightMg : w.netMg ?? 0, pcs: (w.pieceRows ?? []).reduce((s, p) => s + p.pieces, 0) });
// A step's rates × units, in paise, to the tenth of a paisa a rate may have, as the server bills them (workforce.rs, work_charge).
export const unitsPaise = (b: RateBasis, u: { mg: number; pcs: number }, p: StepRates) => (b.grams ? Math.round(u.mg * rateMilliOf(p.ratePaise, p.rateMilli) / 10000) : 0) + (b.pieces ? Math.round(u.pcs * rateMilliOf(p.pieceRatePaise, p.pieceRateMilli) / 10) : 0);
// What a work with its own prices (processOwn) charges its step's customer, both parts at once: each piece row's pieces × its customer rate
// (a work with no rows: processPieces × processPieceRatePaise), plus the net weight (the weight on a difference work) × the rate a gram.
// Mirrors the API's ownCharge.
export type OwnPrices = Pick<ERPRecord,'type'|'netMg'|'weightMg'|'pieceRows'|'processPieces'|'processPieceRatePaise'|'processPieceRateMilli'|'processGramRatePaise'|'processGramRateMilli'>;
export const ownPaise = (w: OwnPrices) => {
 const rows = w.pieceRows ?? [];
 const byPiece = rows.length ? rows.reduce((s, p) => s + Math.round(p.pieces * rateMilliOf(p.customerRatePaise ?? 0, p.customerRateMilli ?? 0) / 10), 0) : Math.round((w.processPieces ?? 0) * rateMilliOf(w.processPieceRatePaise ?? 0, w.processPieceRateMilli ?? 0) / 10);
 return byPiece + Math.round(workUnits(w).mg * rateMilliOf(w.processGramRatePaise ?? 0, w.processGramRateMilli ?? 0) / 10000);
};
// A work's own prices in words: "Ring 10 × ₹5 + Pendant 4 × ₹8 + 12.5 g × ₹2 / g".
export const ownText = (w: OwnPrices) => {
 const rows = w.pieceRows ?? [], mg = workUnits(w).mg;
 return [...rows.map((p, i) => `${p.name || `Row ${i + 1}`} ${p.pieces} × ${moneyRate(p.customerRatePaise, p.customerRateMilli)}`), ...(!rows.length && w.processPieces ? [`${w.processPieces} pcs × ${moneyRate(w.processPieceRatePaise, w.processPieceRateMilli)}`] : []), ...(w.processGramRatePaise || w.processGramRateMilli ? [`${grams(mg)} × ${moneyRate(w.processGramRatePaise, w.processGramRateMilli)} / g`] : [])].join(' + ') || money(0);
};
// The works linked to each step, by step ID: built once for a page, not once a step.
export const worksByStep = (records: ERPRecord[]) => { const by = new Map<string, ERPRecord[]>(); for (const w of records) if (w.kind === 'works' && w.processId) { const list = by.get(w.processId) ?? []; list.push(w); by.set(w.processId, list); } return by; };
// A step's actual figures, from the works linked to it: cost is what its employees' works come to (a step on no template with no work
// yet: its employee's flat rate, planned); value is what the customer pays (the customer's rate × what the works did; on no template the
// step's price), billed the same less the company's own steps (Self), which bill nobody; profit is billed less cost. Mirrors stepBilled.
export interface StepFigures { works: ERPRecord[]; basis: RateBasis; valuePaise: number; billedPaise: number; costPaise: number; profitPaise: number; planned: boolean }
export const stepFigures = (c: Company, p: Process, all: ERPRecord[] = []): StepFigures => {
 // A work saved as pending has posted nothing, so it counts for nothing here either.
 const works = all.filter(w => w.status !== 'draft');
 const basis = rateBasis(c, p), flat = flatRate(basis), own = works.reduce((s, w) => s + (w.processOwn ? ownPaise(w) : 0), 0);
 // A flat step's price goes on its first work without prices of its own; with no works yet it is the planned value.
 const rest = works.filter(w => !w.processOwn), carried = rest.length > 0 || !works.length;
 const valuePaise = own + (flat ? (carried ? p.ratePaise ?? 0 : 0) : rest.reduce((s, w) => s + unitsPaise(basis, workUnits(w), p), 0));
 const billedPaise = p.customerId === selfCustomer ? 0 : valuePaise;
 const costPaise = works.length ? works.reduce((s, w) => s + w.amountPaise, 0) : flat ? p.employeeRatePaise ?? 0 : 0;
 return { works, basis, valuePaise, billedPaise, costPaise, profitPaise: billedPaise - costPaise, planned: !works.length };
};
// One work's share of its step, for its own profit: its own prices (processOwn); else on a template, the customer's rates × what this work
// did; on none, the step's price shared among its works without prices of their own, by their amounts. Profit is that less the work's amount.
export const workBilled = (c: Company, p: Process, w: ERPRecord, stepWorks: ERPRecord[]) => {
 if (p.customerId === selfCustomer || w.status === 'draft') return 0;
 if (w.processOwn) return ownPaise(w);
 const basis = rateBasis(c, p);
 if (!flatRate(basis)) return unitsPaise(basis, workUnits(w), p);
 const shared = stepWorks.filter(x => !x.processOwn && x.status !== 'draft'), all = shared.length ? shared : [w], total = all.reduce((s, x) => s + x.amountPaise, 0);
 return Math.round((p.ratePaise ?? 0) * (total ? w.amountPaise / total : 1 / all.length));
};
// A work's step and job, and what it earns: billed (its share of what the customer pays) less its own amount.
export const workProcess = (c: Company, records: ERPRecord[], w: ERPRecord) => {
 if (!w.processId) return undefined;
 const product = records.find(x => x.kind === 'products' && x.id === w.processProductId), step = product?.processes?.find(p => p.id === w.processId);
 if (!product || !step) return undefined;
 const billedPaise = workBilled(c, step, w, records.filter(x => x.kind === 'works' && x.processId === step.id));
 return { product, step, billedPaise, profitPaise: billedPaise - w.amountPaise, self: step.customerId === selfCustomer };
};
// The customer of a step the company makes for itself (its own work); the API's selfCustomer.
export const selfCustomer = 'self';
export const selfLabel = 'Self (company)';
export const processStatuses: Record<ProcessStatus,string> = { pending:'Pending', 'in-process':'In process', done:'Done' };
// A status's colours as a pill and as a dot, and a profit's (red below zero): whole class names, so Tailwind finds them.
export const processPill: Record<ProcessStatus,string> = { pending:'bg-muted text-muted-foreground', 'in-process':'bg-amber-500/15 text-amber-700', done:'bg-emerald-500/15 text-emerald-700' };
export const processDot: Record<ProcessStatus,string> = { pending:'bg-muted-foreground/40', 'in-process':'bg-amber-500', done:'bg-emerald-500' };
export const profitTone = (paise: number) => paise < 0 ? 'text-red-700' : 'text-emerald-700';
export const processProgress = (p: Pick<ERPRecord,'processes'>) => { const all = p.processes ?? []; const done = all.filter(x => x.status === 'done').length; return { total: all.length, done, running: all.filter(x => x.status === 'in-process').length, percent: all.length ? Math.round(done / all.length * 100) : 0 }; };
// A step's work template while it exists: its name and type.
export const processTemplate = (c: Company, p: Pick<Process,'templateId'>) => p.templateId ? c.workTemplates?.find(t => t.id === p.templateId) : undefined;
// Every product's steps as rows, for the Processes page and a customer's page: the product, the step and its place in the chain.
export interface ProcessRow { product: ERPRecord; step: Process; index: number }
export const processRows = (records: ERPRecord[]): ProcessRow[] => (records ?? []).filter(r => r?.kind === 'products').flatMap(product => (product?.processes ?? []).map((step, index) => ({ product, step, index })));
// Steps grouped as Annex Enterprise's jobs: one product made for one customer (or for the company itself, or with none, for stock). A job is
// done when every step is, in process once one has started, else pending. Its figures are actual (stepFigures): total what the customer
// pays for what its works did (none for the company itself), cost what those works come to, profit the difference; employees are every
// step's group and whoever worked on it. Unfinished jobs first, the newest step first within. href: the job's own page.
export interface ProcessJob { key: string; href: string; name: string; product: ERPRecord; customerId: string; steps: Process[]; figures: Map<string, StepFigures>; employees: string[]; works: number; done: number; running: number; totalPaise: number; donePaise: number; costPaise: number; profitPaise: number; status: ProcessStatus; latest: string }
export const processHref = (productId: string, customerId = '') => `/processes/${productId}/${customerId || 'stock'}`;
export const processJobs = (rows: ProcessRow[], company: Company, records: ERPRecord[]): ProcessJob[] => {
 const jobs = new Map<string, ProcessJob>(), byStep = worksByStep(records);
 for (const { product, step } of rows) {
  const key = `${product.id}|${step.customerId ?? ''}`;
  let j = jobs.get(key);
  if (!j) jobs.set(key, j = { key, href: processHref(product.id, step.customerId), name: step.processName || product.name, product, customerId: step.customerId ?? '', steps: [], figures: new Map(), employees: [], works: 0, done: 0, running: 0, totalPaise: 0, donePaise: 0, costPaise: 0, profitPaise: 0, status: 'pending', latest: '' });
  if (step.processName && j.name === product.name) j.name = step.processName;
  const f = stepFigures(company, step, byStep.get(step.id));
  j.steps.push(step); j.figures.set(step.id, f); j.works += f.works.length; j.totalPaise += f.billedPaise; j.costPaise += f.costPaise; j.profitPaise += f.profitPaise;
  for (const id of [...stepEmployees(step), ...f.works.map(w => w.customerId)]) if (id && !j.employees.includes(id)) j.employees.push(id);
  if (step.status === 'done') { j.done++; j.donePaise += f.billedPaise; } else if (step.status === 'in-process') j.running++;
  if ((step.createdAt ?? '') > j.latest) j.latest = step.createdAt ?? '';
 }
 for (const j of jobs.values()) j.status = j.done === j.steps.length ? 'done' : j.done || j.running ? 'in-process' : 'pending';
 return [...jobs.values()].sort((a, b) => Number(a.status === 'done') - Number(b.status === 'done') || b.latest.localeCompare(a.latest));
};
// A customer or employee as a searchable picker option.
export const partyOption = (c: ERPRecord) => ({ value: c.id, label: c.name + (c.businessName ? ` · ${c.businessName}` : ''), hint: [c.phones?.[0], c.code].filter(Boolean).join(' · '), text: `${c.name} ${c.businessName ?? ''} ${(c.phones ?? []).join(' ')} ${c.code} ${c.gstin ?? ''} ${c.city ?? ''}`, exact: [c.code] });
// One row of a payment: cash (amount and method), fine metal, or a fine cut that settles fine at a rate per gram (amount = fine × rate).
// A fine or fine cut row may carry the metal's weight and touch (purity): its fine is then weight × touch, as on a bill line.
// The form leaves them off at 100% purity, so the weight is the fine.
// A fine cut's rate is ratePaise a gram, or rateKgPaise a kg when its metal is weighed in kg (ratePaise then holds it a gram, rounded).
export interface PayPart { mode: 'cash'|'fine'|'cut'; amountPaise: number; method: string; fineMg: number; ratePaise: number; rateMilli?: number; rateKgPaise?: number; weightMg?: number; touchBps?: number }
export const payMethods = ['Cash','Bank transfer','UPI','Card','Cheque'];
// The UPI link a QR code pays with: the business's UPI ID, its name, the amount and the bill's reference (printed bills, the counter).
export const upiLink = (upi: string, name: string, paise: number, reference: string) => `upi://pay?pa=${encodeURIComponent(upi)}&pn=${encodeURIComponent(name.slice(0, 50))}${paise > 0 ? `&am=${(paise / 100).toFixed(2)}` : ''}&cu=INR&tn=${encodeURIComponent(reference)}`;
// One row of a cash counter: how many notes or coins of one value; "other" cash is one row of its amount.
export interface NoteCount { valuePaise: number; count: number }
export const noteValues = [500,200,100,50,20,10,5,2,1];
// The change to hand back, biggest notes first; paise below a rupee stay as they are.
export function changeNotes(paise: number) {
 const out: NoteCount[] = []; let left = paise;
 for (const note of noteValues) { const count = Math.floor(left / (note * 100)); if (count) out.push({ valuePaise: note * 100, count }); left -= count * note * 100; }
 return { notes: out, left };
}
export const notesLabel = (notes: NoteCount[]) => notes.map(n => `${n.count} × ${money(n.valuePaise)}`).join(' + ');
// root: the one root account of the whole server, for its whole life; it alone sees backups.
// signature: the person's own saved signature (an image ID), used to accept AES invoices with a signature.
export interface User { id: string; name: string; email: string; username?: string; role: string; roleId?: string; active: boolean; root?: boolean; signature?: string;
 /** Root let this person see live rates (MCX and live bullion feeds); root always sees them without permission. */
 liveRate?: boolean;
 /** uploadMb: how many MB of files this person may keep in Storage and the CAD Designer; none: only the company's own limit holds.
  * uploadedBytes: what they keep there now, which the Team page alone is told. */
 uploadMb?: number; uploadedBytes?: number }
/** Live rates (MCX Futures, Alt+R, and /liverates): root always sees them without permission; other logged-in users need permission. */
export const canLiveRate = (user: Pick<User, 'root' | 'liveRate'> | null | undefined) => !!(user?.root || user?.liveRate);
// An AES acceptance (backend aes_pages.rs): who accepted and when, the signature image when signed, and an open asking to take it back
// (undoBy: the company that asked; the other one approves).
export interface AesAcceptance { at: string; byName: string; sign?: string; undoBy?: string; undoByName?: string; undoAt?: string }
// Business details from registration; goldMg and silverMg are the metal stock balances.
// bank and upi: the account and UPI ID the business is paid into, printed as Pay to on bills, estimates and orders.
// industry: what kind of business it is (industry.ts); worksIn: gold, silver or general, chosen on registering.
export interface Company { id: string; name: string; slug: string; username?: string; currency: string; businessType?: string; industry?: string; worksIn?: string; email?: string; phone?: string; address?: string; city?: string; state?: string; pincode?: string; gstin?: string; gstinVerified?: boolean; pan?: string; bank?: BankDetails; upi?: string; logo?: string; logoFit?: LogoFit; goldMg?: number; silverMg?: number; metalsMg?: Record<string,number>; print?: PrintSettings; printRoutes?: PrintRoutes; settings?: Settings; workTemplates?: WorkTemplate[] | null; processTypes?: ProcessType[] | null; rangeGroups?: RangeGroup[] | null; categoryColors?: Record<string,string>; trendingCategories?: Record<string,Record<string,number>> }
export const categoryColor = (c: Pick<Company, 'categoryColors'> | null | undefined, name?: string) => { if (!name || !c?.categoryColors) return ''; return c.categoryColors[name] ?? Object.entries(c.categoryColors).find(([k]) => k.toLowerCase() === name.toLowerCase())?.[1] ?? ''; };
// categoryPrice is a category's default price in paise a gram (a piece when the metal counts in pieces), 0 when it has none.
export const categoryPrice = (prices: Record<string, number>, name?: string) => { const n = name?.trim().toLowerCase(); return n ? Object.entries(prices).find(([k]) => k.toLowerCase() === n)?.[1] ?? 0 : 0; };
// stockCost is what a product's stock costs at a rate: by its weight, or by its pieces when it has no weight. Mirrors pages.rs.
export const stockCost = (weightMg: number, pieces: number, ratePaise: number) => weightMg > 0 ? Math.round(weightMg * ratePaise / 1000) : Math.max(0, pieces) * ratePaise;
// How the company works: the metal the app opens in (oneMetal: the only one, with no Gold | Silver switch),
// decimals for weights, low stock and low rack emails (mailTo empty: the business email), rack auto-remove: lines of
// rackClearMg or less, unused for rackClearAfter months or days, come off their rack, and rackLowMg: the weight
// a rack counts as low at unless it has its own (0: no alert). rackRefillRangeBps: nearest touch range (bps) for
// temporary-rack refills (0: 300 bps, i.e. ±3%). aesSendOff and aesReceiveOff stop invoices going to
// and coming from other companies on AnnexOne. metals: every metal and how its weights show, in the company's order. Mirrors the API's settingsOf.
// workDays and workMinutes: the working month and day a new employee cost estimate starts with (0: 26 days, 8 hours).
export interface Settings { metal: Metal; oneMetal: boolean; weightDecimals: number; metals: MetalSetting[]; lowStockMail: boolean; mailTo: string[]; rackClear: boolean; rackClearMg: number; rackClearAfter: number; rackClearUnit: 'months'|'days'; rackLowMg: number; rackRefillRangeBps?: number; aesSendOff: boolean; aesReceiveOff: boolean; workDays: number; workMinutes: number;
 // Customer dues (Settings → Notifications): a customer owing at least dueMinPaise and dueMinFineMg (0: any) whose last payment (with
 // none yet, its first bill) is more than dueDays old gives a notification (dueMail: and an email), again every dueDays. Mirrors the API's Settings.
 dueAlert?: boolean; dueDays?: number; dueMinPaise?: number; dueMinFineMg?: number; dueMail?: boolean;
 // retailNoTax: a new retail bill starts Without tax. aesAccept: how a received AES invoice is accepted, '' with a click, 'sign' with a signature.
 retailNoTax?: boolean; aesAccept?: ''|'sign';
 // Product auto-remove (stats service productclear.rs): a product's stock line of productClearMg or less (or the product's own
 // clearMg), unused for productClearAfter months or days, comes off the product and its racks; the product's History shows it.
 productClear?: boolean; productClearMg?: number; productClearAfter?: number; productClearUnit?: 'months'|'days';
 // gst: how the business charges GST (Settings → Business → GST; industry.ts gstOf); none saved: its industry's, registered.
 gst?: GSTSetup }
// Mirrors the API's GSTSetup and PriceSlab: scheme '' registered, 'composition' or 'none' (no tax charged); what a new product starts with;
// the slab by price (products taxed by price take its low or high slab by one piece's value); itc: a restaurant or caterer takes input tax credit.
export interface PriceSlab { limitPaise: number; lowBps: number; highBps: number }
export interface GSTSetup { scheme: ''|'composition'|'none'; taxBps: number; hsn: string; priceSlab?: PriceSlab; itc?: boolean }
export const settingsOf = (c: Company): Settings => { const metals = metalsOf(c.settings), s = { metal:'Gold', oneMetal:false, weightDecimals:3, lowStockMail:true, rackClear:false, rackClearMg:0, rackLowMg:0, rackRefillRangeBps:0, aesSendOff:false, aesReceiveOff:false, workDays:0, workMinutes:0, dueAlert:false, dueDays:30, dueMinPaise:0, dueMinFineMg:0, dueMail:false, ...c.settings, mailTo: c.settings?.mailTo ?? [], rackClearAfter: c.settings?.rackClearAfter || 6, rackClearUnit: c.settings?.rackClearUnit || 'months' as const, metals }; return metals.some(m => m.name === s.metal) ? s : { ...s, metal: metals[0].name }; };
// Nearest touch range (bps) used when matching temporary racks to refill a rack line; unset or 0 means ±3% (300 bps).
export const refillRangeBps = (s?: Partial<Settings>) => s?.rackRefillRangeBps && s.rackRefillRangeBps > 0 ? s.rackRefillRangeBps : 300;
// A metal and how its weights show: decimals (precision) and the unit lists show them in. Entry and PDFs stay in grams. Mirrors the API's MetalSetting.
// An imitation metal (Brass) has no touch: no fine, no stock per touch or range groups; its stock and racks hold weight and pieces.
// Its default profit rate (paise a gram) and profit wastage (bps) are Statistics' profit on a bill line whose product is not
// among the products (v1.72); the sale and purchase defaults before them are no longer kept.
// qty: how an imitation metal (General) is counted on bills: by weight (blank) or by pieces ('pcs': pieces and a rate per piece, no weight).
export interface MetalSetting { name: string; type: 'precious'|'imitation'; unit: 'g'|'kg'; decimals: number; qty?: 'pcs'; saleRatePaise?: number; purchaseRatePaise?: number; saleWastageBps?: number; purchaseWastageBps?: number; profitRatePaise?: number; profitWastageBps?: number }
// The company's metals in its order; before they are first saved, Gold and Silver. Gold and Silver can be removed while nothing holds them. Mirrors the API's metalsOf.
export function metalsOf(s?: Partial<Settings>): MetalSetting[] {
 const saved = s?.metals ?? [], decimals = s?.weightDecimals ?? 3;
 if (!saved.length) return (['Gold','Silver'] as const).map(name => ({ name, type:'precious' as const, unit:'g' as const, decimals }));
 return saved.map(m => m.name === 'Gold' || m.name === 'Silver' ? { ...m, type: 'precious' as const } : m);
}
export const metalSetting = (s: Settings, metal: string): MetalSetting => s.metals.find(m => m.name === metal) ?? { name: metal, type: 'precious', unit: 'g', decimals: s.weightDecimals };
// An imitation metal has no touch, fine or range groups. Mirrors the API's isImitation.
export const isImitation = (s: Settings, metal: string) => metalSetting(s, metal).type === 'imitation';
// An imitation metal counted in pieces (Settings → Metal and weights): its bill lines take pieces and a rate per piece, no weight.
export const countsPieces = (s: Settings, metal: string) => { const m = metalSetting(s, metal); return m.type === 'imitation' && m.qty === 'pcs'; };
// The imitation metals the Settings page adds in one click.
export const imitationMetals = ['Brass', 'Merable'];
// A metal the company adds is named in letters, digits, spaces and hyphens. Mirrors the API's metalNamePattern.
export const metalName = /^[A-Za-z][A-Za-z0-9 -]{1,29}$/;
// An invoice another company on AnnexOne billed to this one: what its printed bill shows, the seller, and this company as the seller's customer.
export type AesInvoice = ERPRecord & { from: Company; party: ERPRecord };
// A customer whose GSTIN a company on AnnexOne holds. Nothing goes there until the seller confirms it: state ask, yes or no. Several
// companies may give a GSTIN that AnnexOne has not verified (company.gstinVerified), each in a row of its own.
export interface AesMatch { customer: Pick<ERPRecord,'id'|'code'|'name'|'gstin'>; company: Company; joined: string; state: 'ask'|'yes'|'no'; invoices: number }
// A product process another company on AnnexOne makes for this one (its customer on AES): the step, how far it is, and its cost
// (the customer's rate). Who makes it and what that worker is paid stay with the maker. Mirrors the API's aesJob.
// ratePaise/pieceRatePaise are per unit ('g', 'piece', 'both'; blank: the whole step); amountPaise is what it costs so far, from the maker's works.
export interface AesJob { id: string; code: string; name: string; status: ProcessStatus; ratePaise?: number; rateMilli?: number; pieceRatePaise?: number; pieceRateMilli?: number; unit?: ''|'g'|'piece'|'both'; place?: number; amountPaise?: number; createdAt?: string; completedAt?: string; product: Pick<ERPRecord,'id'|'code'|'name'|'metal'>; from: Company }
// One entry in the company's notifications; link is the page it opens.
// A notification: kind says what it is about (blank on ones from before kinds: noticeKind reads it from the page it opens),
// from whom it came or whom it is about, ref the code it names. Archived ones leave the inbox.
export type NoticeKind = 'aes'|'match'|'process'|'order'|'payment'|'comment'|'care'|'problem'|'due'|'work-due'|'reminder'|'security'|'plan'|'account'|'payout'|'other';
export interface Notice { id: string; kind?: NoticeKind; text: string; link: string; from?: string; ref?: string; read: boolean; archived?: boolean; at: string }
// Mirrors the links each kind's notices open (the notice* kinds in mdl.rs).
export function noticeKind(n: Pick<Notice,'kind'|'link'>): NoticeKind {
 if (n.kind) return n.kind;
 const [path, query = ''] = n.link.split('?'), tab = new URLSearchParams(query).get('tab') ?? '';
 if (path.startsWith('/aes')) return tab === 'matches' ? 'match' : tab === 'processes' ? 'process' : 'aes';
 if (path.startsWith('/links')) return tab === 'orders' ? 'order' : tab === 'pay' ? 'payment' : tab === 'comments' ? 'comment' : 'other';
 if (path.startsWith('/care')) return tab === 'problems' ? 'problem' : 'care';
 if (path.startsWith('/root')) return 'problem';
 if (path.startsWith('/customers')) return 'due';
 if (path.startsWith('/works')) return 'work-due';
 if (path.startsWith('/reminders')) return 'reminder';
 if (path.startsWith('/plans')) return 'plan';
 if (path.startsWith('/settings')) return tab === 'devices' ? 'security' : tab === 'payments' ? 'payout' : 'account';
 return path === '/' ? 'account' : 'other';
}
// A page shared outside the company: a shopping link (chosen products, taking orders) or a customer link (one customer's account behind a user ID and password).
// No expiresAt: it never ends. Products: productIds, else group, else all of its metal. show: what visitors see of a product.
// about: the shop's About us page; showAddress puts the business address on its Contact us page. description, keywords and
// noIndex: what search engines and shared links show of a shop (the API's site.rs); a shop's banner title and image are its
// title and picture there.
export interface Link { id: string; type: 'shop'|'customer'; token: string; name: string; active: boolean; expiresAt?: string; bannerImage: string; bannerTitle: string; bannerText: string; about: string; showAddress: boolean; description?: string; keywords?: string[] | null; noIndex?: boolean; slug: string; metal: string; group: string; productIds: string[]|null; categories?: string[]|null; show: string[]|null; kind?: LinkKind; pay?: LinkPay; noComments?: boolean; customerId: string; customerName: string; login: string; views: number; orders: number; createdAt: string }
// Since v1.33 a shop is a site on AnnexOne Cloud (lib/cloud.ts): no new shopping link is made, and those made before keep their
// orders and settings. A customer link is unchanged.
export type LinkInput = Pick<Link,'type'|'name'|'expiresAt'|'bannerImage'|'bannerTitle'|'bannerText'|'customerId'|'login'|'slug'|'description'|'keywords'|'noIndex'> & { password: string };
// A shopping link sells retail (a price a piece) or wholesale (weight, touch, wastage, variants; the business confirms the
// price). LinkPay is how a retail order could be paid while AnnexOne took payments online (until v1.75): older links keep it.
export type LinkKind = 'retail'|'wholesale';
export type LinkPay = ''|'online'|'both'|'later';
export interface WebBuyer { name: string; business: string; phone: string; email: string; address: string; city: string; state: string; gstin: string }
// A web order's line: a weight (wholesale) or pieces at a price each (retail), of a product or one of its variants.
export interface WebLine { productId: string; name: string; code: string; variantId?: string; variant?: string; touchBps: number; weightMg: number; pieces: number; pricePaise?: number; amountPaise?: number; note: string }
// An online payment of a web order, through AnnexOne's PhonePe until v1.75 removed it: orders paid so before still show it.
export interface WebPay { amountPaise: number; state: 'pending'|'paid'|'failed'|'refunded'; paid?: { at: string; method: string; ref?: string; mode?: string } }
// An order placed on a shopping link. It waits outside the books until the team accepts it, which makes an order; orderStatus is how far that has got.
// match: customer and annex mean they signed in, so it is certain; gstin, phone and email are what the system found, for the team to check.
export interface WebOrder { id: string; code: string; track: string; linkName: string; metal: string; status: 'new'|'accepted'|'rejected'|'unpaid'; kind?: string; totalPaise?: number; pay?: WebPay; buyer: WebBuyer; note: string; lines: WebLine[]; match: string; customerId: string; customerName: string; annexName: string; orderId: string; orderCode: string; orderStatus?: string; reason: string; createdAt: string; shopperId?: string }
export interface TicketMessage { id: string; from: 'customer'|'team'; by: string; text: string; at: string }
export interface Ticket { id: string; code: string; track: string; topic: string; status: 'open'|'working'|'resolved'; name: string; phone: string; email: string; linkName: string; messages: TicketMessage[]; createdAt: string }
export const careTopics: Record<string,string> = { bill:'Wrong invoice or balance', order:'A problem with an order', payment:'A problem with a payment', account:'My ID or password', fraud:'A suspicious link, call or message', privacy:'My personal data', other:'Something else' };
export const safetyTopic = (topic: string) => topic === 'fraud' || topic === 'privacy';
// ----- plans, problem reports and the root console (plans.rs, care.rs, root.rs, block.rs) -----
// What the account may use now, from every sign-in reply. The API refuses the rest whatever the page shows; the app only
// hides it. full: every feature; source: root, subscription, default (no live subscription) or open (no default plan yet).
export interface Access { plan: string; planId?: string; full: boolean; features: string[] | null; maxUsers?: number; maxCompanies?: number; endsAt?: string; free?: boolean; source: 'root'|'subscription'|'default'|'open'; ended?: string; suspended?: string }
let access: Access | null = null;
// Set at sign-in, before the first page draws; a change (root gave another plan) reloads the page.
export const setAccess = (x: Access | null) => { access = x; };
// AnnexOne Desktop's parts, each opened on its own by a plan and each needing the app itself (printing). Mirrors the API's desktopParts.
export const desktopParts = ['instant', 'layouts', 'scale', 'barcode'];
// The plan opens feature f ('' is in every plan). Before any access is known, nothing is hidden: the API still decides.
export const hasFeature = (f: string): boolean => {
	if (!f) return true;
	if (!access) return true;
	if ((f === 'printing' || desktopParts.includes(f)) && (access.free || access.plan?.toLowerCase() === 'free')) return false;
	if (desktopParts.includes(f) && !hasFeature('printing')) return false;
	return access.full || !!access.features?.includes(f);
};
// The feature each kind of record (or module) needs; customers, products and metal stock are in every plan. Mirrors the API's kindFeatures.
export const kindFeatures: Record<string,string> = { planner:'reminders', invoices:'invoices', retail:'retail', estimates:'estimates', payments:'payments', orders:'orders', racks:'racks', expenses:'expenses', employees:'work', works:'work', wages:'work' };
// The feature each page needs, by its address.
export const pageFeatures: Record<string,string> = { '/planner':'reminders', '/invoices':'invoices', '/purity':'invoices', '/retail':'retail', '/estimates':'estimates', '/payments':'payments', '/orders':'orders', '/racks':'racks', '/processes':'processes', '/marginer':'marginer', '/expenses':'expenses', '/reminders':'reminders', '/employees':'work', '/works':'work', '/wages':'work', '/aes':'aes', '/ai':'ai', '/predictions':'ai', '/scanner':'scanner', '/apis':'layouts' };
export const pageOpens = (href: string) => hasFeature(pageFeatures[href] ?? '');
// The features' names, as the root console lists them (the API's featureList).
export const featureLabels: Record<string,string> = { invoices:'Invoices', retail:'Retail invoices', estimates:'Estimates', payments:'Payments', orders:'Orders', racks:'Racks', processes:'Processes', marginer:'Cost marginer', expenses:'Expenses & Incomes', reminders:'Annex Reminder', work:'Employees and works', aes:'Annex Ecosystem', care:'Customer care', ai:'Statistics', scanner:'Phone scanner', printing:'AnnexOne Desktop', instant:'Instant Print', layouts:'Print layouts', scale:'Weighing scale', barcode:'Barcode scanner', team:'Team members', firms:'More companies' };
export const accessLabel = (x: Access) => `${x.plan}${x.free ? ' · free' : ''}${x.endsAt ? ` · until ${dateLabel(new Date(new Date(x.endsAt).getTime() - 1000).toISOString())}` : ''}`;
export interface Feature { key: string; label: string; group: string; about: string }
export interface Plan { id: string; name: string; about: string; pricePaise: number; days: number; features: string[] | null; maxUsers: number; maxCompanies: number; storageMb?: number; default: boolean; active: boolean; createdAt?: string; updatedAt?: string }
export interface Subscription { accountId: string; planId: string; full: boolean; free: boolean; startsAt: string; endsAt?: string; note: string; by: string; updatedAt: string }
// gstinVerified: root checked that the GSTIN is theirs; gstinOthers: how many other companies give the same one.
export interface RootCompany { id: string; name: string; slug: string; gstin: string; gstinVerified?: boolean; gstinOthers: number; city: string; state: string; main: boolean; createdAt: string }
export interface RootMember { id: string; liveRate?: boolean; name: string; email: string; username: string; role: string; active: boolean; company: string; createdAt: string }
export interface RootAccount { id: string; name: string; email: string; username: string; root?: boolean; liveRate?: boolean; storageMb?: number; active: boolean; createdAt: string; deleteAt?: string; companies: RootCompany[] | null; team: RootMember[] | null; subscription?: Subscription; access: Access }
export interface RootOverview { accounts: number; users: number; activeUsers: number; companies: number; plans: number; subscriptions: number; free: number; ended: number; suspended: number; problems: number; blocks: number; defaultPlan: string }
export interface Problem { id: string; code: string; topic: string; status: 'open'|'working'|'resolved'; by: string; email: string; company: string; slug: string; page: string; device: string; version: string; messages: { id: string; from: 'user'|'root'; by: string; text: string; at: string }[] | null; createdAt: string; updatedAt: string }
export const problemTopics: Record<string,string> = { bug:'Something does not work', data:'Wrong numbers or data', slow:'Slow or not loading', print:'Printing', account:'Sign-in, account or devices', plan:'My plan or billing', idea:'An idea', other:'Something else' };
export interface Block { id: string; kind: 'device'|'client'; ip: string; device: string; user: string; company: string; reasons: string[] | null; points: number; at: string; until?: string; liftedAt?: string; liftedBy?: string }
export interface SafetyReport { shopLinks: number; customerLinks: number; stopped: number; noEnd: number; endingSoon: number; waiting: number; safety: number; refused: number; recent: { at: string; ip: string; detail: string }[]|null }
export interface PublicTicket { code: string; topic: string; status: string; name: string; messages: TicketMessage[]; seller: string; createdAt: string }
// A date and time in the viewer's own zone, for end times and messages.
export const whenLabel = (at: string) => new Intl.DateTimeFormat('en-IN', { day:'2-digit', month:'short', year:'numeric', hour:'2-digit', minute:'2-digit' }).format(new Date(at));
// One of the businesses an owner's account runs (up to 5), each with its own GSTIN, details and books; main is the one it registered,
// which also opens with the account's password. pin: this device keeps an M-Pin for it (Settings → Devices); every switch asks for it.
// password: it has a password of its own (signs in straight to it); private: off the company switch, no M-Pin (settings.rs).
export interface Firm { id: string; name: string; username?: string; gstin: string; city: string; main: boolean; pin: boolean; password?: boolean; private?: boolean }
export const maxFirms = 5;
// How documents print, shared by the company: page size and orientation (blank: portrait; two copies on one sheet are always
// landscape), copies on one sheet, which copies, which details, the signature. accent: the colour of the title, rules and table
// heads; textSize and margin scale the page; terms (and the UPI QR code, show upiQr) print on bills, estimates and orders; footer
// is a line at the foot of every page. Mirrors the API's PrintSettings. The bank account and UPI ID are business details (Company).
export interface BankDetails { name: string; holder: string; account: string; ifsc: string; branch: string }
export interface PrintSettings { pageSize: 'A4'|'A5'|'Letter'|'Legal'|'Custom'; orientation?: ''|'landscape'; perPage: 1|2; copies: string[]; show: string[]; signImage: string; signLabel: string; logoImage?: string;
 accent?: PrintAccent; textSize?: TextSize; margin?: ''|'narrow'|'wide'; terms?: string; footer?: string; statement?: StatementPrint;
 // pages: each print page's own settings (Settings → Printing's sidebar), over these. page: set on the settings forPage made for a
 // page, so they are not made again (never saved).
 pages?: Partial<Record<PrintPage, PagePrint>>; page?: PrintPage; codes?: CodeLook; fine?: FinePrint;
 // pdf: how PDFs that are downloaded or sent look when they have settings of their own (own), apart from what prints (forPDF).
 pdf?: PdfPrint }
export type PdfPrint = Partial<Omit<PrintSettings, 'pdf'|'page'>> & { own?: boolean };
// A printout's small settings (Settings → Printing → Fine settings; the API's FINE): the sheet of a Custom page and each margin in
// mm (blank: as Margins says), the text in % of the chosen size, the rows' height in %, the room left at the top for the company's
// own printed letterhead (then its heading is not printed), the height of the signature and of the UPI QR code in mm, the table
// lines, the made-on line and page numbers, and a colour in place of the named ones.
export interface FinePrint { widthMm?: number; heightMm?: number; topMm?: number; rightMm?: number; bottomMm?: number; leftMm?: number; textPct?: number; rowPct?: number; letterheadMm?: number; signMm?: number; qrMm?: number;
 lines?: ''|'none'|'grid'|'bold'; stamp?: ''|'hide'; pageNo?: ''|'hide'; colour?: string }
// The small settings without those of the sheet, for what lies on another one.
const offSheet = ({ widthMm: _w, heightMm: _h, topMm: _t, rightMm: _r, bottomMm: _b, leftMm: _l, ...rest }: FinePrint = {}): FinePrint => rest;
/** The company as its PDFs are drawn: with the PDFs' own settings when it has them, else as it prints. */
export const forPDF = (c: Company): Company => { const p = c.print?.pdf; return p?.own ? { ...c, print: { ...p, logoImage: c.print?.logoImage } as PrintSettings } : c; };
// How every barcode and QR code the company prints looks (Settings → Printing → Barcodes and QR codes; the API's CodeLook): the
// barcode type for codes that name none, its text, height and bar width; the QR code's error correction, module shape and text;
// the clear edge around both in modules (quiet); the colours. A choice left out is the app's own (codes.ts codeDefaults).
export interface CodeLook { barFormat?: 'CODE128'|'CODE39'|'EAN13'|'EAN8'|'UPC'|'ITF14'|'codabar'; barText?: 'show'|'hide'; barHeight?: 'short'|'normal'|'tall'; barWidth?: 'thin'|'normal'|'bold';
 qrLevel?: 'L'|'M'|'Q'|'H'; qrStyle?: 'square'|'rounded'|'dots'; qrText?: 'show'|'hide'; quiet?: '0'|'1'|'2'|'4'; dark?: string; light?: string }
// Print pages (the API's settings.rs): each kind of printout has a page in Settings → Printing. A page follows the general
// settings until it is given its own (own): then its sheet, copies, colour, details, logo, signature, terms and footer are its
// own. Any page may name a layout AnnexOne Desktop made for its kind (layoutId: Instant Print prints with it in place of the
// PDF), the computer and printer Instant Print sends it to (deviceId, printer; blank: the document's route) and how many times
// it prints (prints).
export type PrintPage = 'invoice-tax'|'invoice'|'retail'|'delivery'|'estimates'|'orders'|'payments'|'works'|'racks'|'products'|'statement'|'employee';
export type PagePrint = Partial<Omit<PrintSettings,'statement'|'pages'|'page'>> & { own?: boolean; layoutId?: string; deviceId?: string; printer?: string; prints?: number };
// Each page: its label, what it prints, the layout type its layouts are made for, and whether it lies on the statements' sheet.
// onLabel: the page prints labels on a label printer (at the label size of Settings → Label printing), never on a sheet.
export const printPages: { key: PrintPage; label: string; note: string; layout: string; statement?: boolean; onLabel?: boolean }[] = [
 { key:'invoice-tax', label:'Invoice · with tax', note:'Tax invoices, purchases and returns with GST', layout:'invoice' },
 { key:'invoice', label:'Invoice · without tax', note:'Sales and purchase invoices without tax', layout:'invoice' },
 { key:'retail', label:'Retail bill', note:'Retail invoices', layout:'retail' },
 { key:'delivery', label:'Delivery slip', note:'The delivery slip of a saved invoice or retail bill: the goods handed over, for the party to sign', layout:'invoice' },
 { key:'estimates', label:'Estimate', note:'Estimates', layout:'invoice' },
 { key:'orders', label:'Order', note:'Orders and order slips', layout:'invoice' },
 { key:'payments', label:'Payment', note:'Payment receipts and vouchers', layout:'payment' },
 { key:'works', label:'Works', note:'Work entries', layout:'work' },
 { key:'racks', label:'Racks', note:'Rack labels', layout:'rack', onLabel:true },
 { key:'products', label:'Products', note:'Product QR and barcode labels: Instant print QR code, Instant print barcode and Print label', layout:'product', onLabel:true },
 { key:'statement', label:'Customer statement', note:'Customer and settled statements', layout:'statement', statement:true },
 { key:'employee', label:'Employee statement', note:'Employee and settled work statements', layout:'employee', statement:true },
];
// The page a record prints on; none for what has no page (products, expenses…).
export const pageOfRecord = (r: Pick<ERPRecord,'kind'|'noTax'>): PrintPage | '' => ({ invoices: r.noTax ? 'invoice' : 'invoice-tax', retail: 'retail', estimates: 'estimates', orders: 'orders', payments: 'payments', works: 'works', racks: 'racks', customers: 'statement', employees: 'employee' } as Partial<Record<Kind, PrintPage>>)[r.kind] ?? '';
// The company as a page prints: the general settings, or the page's own over them; a statement page's own sheet becomes the
// statements' sheet. Made once: settings already made for a page stay as they are (an Instant Print window's choice on them too).
export function forPage(c: Company, page: PrintPage | ''): Company {
 if (!page || c.print?.page) return c;
 const base = printOf(c), own = c.print?.pages?.[page];
 if (!own?.own) return { ...c, print: { ...base, page, show: page === 'delivery' ? [...new Set([...base.show, ...slipDefaults])] : base.show } };
 const p: PrintSettings = { ...base, page, pageSize: own.pageSize ?? 'A4', orientation: own.perPage === 2 ? 'landscape' : own.orientation ?? '', perPage: own.perPage === 2 ? 2 : 1, copies: own.copies?.length ? own.copies : ['Original'], show: own.show ?? [],
  signImage: own.signImage ?? '', signLabel: own.signLabel ?? '', logoImage: own.logoImage ?? '', accent: own.accent ?? '', textSize: own.textSize ?? '', margin: own.margin ?? '', terms: own.terms ?? '', footer: own.footer ?? '', fine: own.fine };
 if (printPages.find(x => x.key === page)?.statement) p.statement = { pageSize: p.pageSize, orientation: p.orientation ?? '', margin: p.margin ?? '', perPage: p.perPage, textSize: p.textSize || 'normal', fine: p.fine };
 return { ...c, print: p };
}
// A page's own entry (empty: it follows the general settings and prints the PDF the usual way).
export const pagePrintOf = (c: Company | null | undefined, page: PrintPage | ''): PagePrint => (page && c?.print?.pages?.[page]) || {};
// A company layout AnnexOne Desktop made (the API's PrintingLayout); preset: built in (the product labels).
// A layout made on one of the company's own APIs (Label APIs), with the kind of record it prints (GET /printing/labels).
export interface ApiLabel { id: string; name: string; paper: string; kind: Kind }
export interface PrintLayout { id: string; name: string; type: string; paper: string; widthMm: number; heightMm: number; preset?: boolean; hidden?: boolean; useForType?: boolean; updatedBy?: string; updatedAt?: string }
// Statements' own sheet (Settings → Printing → Statements), apart from the bills' and payments' above; none is A4 portrait.
// textSize: blank prints at the invoices' size; 'normal' is normal whatever they use.
// fine: set by forPage for a statement page with its own settings (never saved here).
export interface StatementPrint { pageSize: PrintSettings['pageSize']; orientation: ''|'landscape'; margin: ''|'narrow'|'wide'; perPage: 1|2; textSize?: TextSize|'normal'; fine?: FinePrint }
// How big printouts' text is: blank is normal. Each size scales every font of the PDF. Mirrors the API's textSizes.
export type TextSize = ''|'xsmall'|'small'|'large'|'xlarge'|'xxlarge';
export const textSizes: [size: TextSize, label: string, scale: number][] = [['xsmall','Extra small',0.84],['small','Small',0.92],['','Normal',1],['large','Large',1.1],['xlarge','Extra large',1.22],['xxlarge','Huge',1.36]];
export const textScale = (t?: string) => textSizes.find(x => x[0] === (t === 'normal' ? '' : t ?? ''))?.[2] ?? 1;
// Whether a document's sheet lies landscape: chosen so, or two copies side by side.
export const landscapeOf = (p: PrintSettings) => p.perPage === 2 || p.orientation === 'landscape';
export { printAccents, type PrintAccent } from './accents';
export const pageSizes = ['A4','A5','Letter','Legal'] as const;
// A document's sheet in millimetres, upright: one of the usual sizes, or the company's own.
const sheets: Record<string, [number, number]> = { A4: [210, 297], A5: [148, 210], Letter: [215.9, 279.4], Legal: [215.9, 355.6] };
export const sheetOf = (p: Pick<PrintSettings,'pageSize'|'fine'>): [number, number] => p.pageSize === 'Custom' && p.fine?.widthMm && p.fine.heightMm ? [p.fine.widthMm, p.fine.heightMm] : sheets[p.pageSize] ?? sheets.A4;
export const copyNames = ['Original','Duplicate','Triplicate'];
// The details a printout can show; the same list the API accepts.
export const printParts: [group: string, parts: [key: string, label: string][]][] = [
 ['Business', [['businessType','Business type'],['companyAddress','Address, city, state, PIN'],['companyPhone','Phone'],['companyEmail','Email'],['companyGstin','GSTIN'],['companyPan','PAN']]],
 ['Customer or supplier', [['partyBusiness','Business name'],['partyAddress','Address'],['partyPhone','Phone numbers'],['partyEmail','Email'],['partyGstin','GSTIN']]],
 ['Document', [['hsn','HSN codes'],['bags','Bag details'],['balance','Balance before and after'],['notes','Notes'],['comments','Comments'],['signature','Authorised signature'],['amountWords','Total in words'],['upiQr','UPI QR code to pay what is due']]],
 ['Delivery slip', [['slipTouch','Purity and fine'],['slipRates','Rates and amounts'],['slipReceiver','Receiver’s signature']]],
];
// What a delivery slip shows while its page follows General (General has no delivery slip details): the receiver's signature.
export const slipDefaults = ['slipReceiver'];
const slipParts = ['slipTouch','slipRates','slipReceiver'];
// The details each print page prints (pdf.ts draws them so): the business's on every page; the party's where the page names
// one (a retail bill prints its buyer's business, phones and city; an employee has no business or GSTIN); the rest only on the
// documents that carry them. General lists them all, as every page follows it. Settings → Printing shows a page only its own.
// A company that never saved its print settings shows every detail, but a delivery slip's touch and rates only once chosen.
const allParts = printParts.flatMap(([, parts]) => parts.map(([key]) => key)).filter(key => key !== 'slipTouch' && key !== 'slipRates');
const business = ['businessType','companyAddress','companyPhone','companyEmail','companyGstin','companyPan'], party = ['partyBusiness','partyAddress','partyPhone','partyEmail','partyGstin'];
const billParts = ['hsn','bags','notes','comments','signature','amountWords','upiQr'];
export const pageParts: Record<PrintPage, string[]> = {
 'invoice-tax': [...business, ...party, ...billParts, 'balance'], invoice: [...business, ...party, ...billParts, 'balance'],
 retail: [...business, 'partyBusiness', 'partyAddress', 'partyPhone', 'notes', 'comments', 'signature', 'amountWords', 'upiQr'],
 delivery: [...business, ...party, 'hsn', 'bags', 'notes', 'signature', ...slipParts],
 estimates: [...business, ...party, ...billParts], orders: [...business, ...party, ...billParts],
 payments: [...business, ...party, 'balance', 'notes', 'comments', 'signature', 'amountWords'],
 works: [...business, 'partyAddress', 'partyPhone', 'partyEmail', 'notes', 'comments', 'signature'],
 racks: [...business, 'notes'], products: [],
 statement: [...business, ...party, 'signature'], employee: [...business, 'partyAddress', 'partyPhone', 'partyEmail', 'signature'],
};
/** The details a page (or General, every one) can show, grouped as printParts groups them. */
export const printPartsFor = (page: PrintPage | 'general'): typeof printParts => page === 'general' ? printParts.filter(([group]) => group !== 'Delivery slip') : printParts.map(([group, parts]) => [group, parts.filter(([key]) => pageParts[page].includes(key))] as [string, [string, string][]]).filter(([, parts]) => parts.length);
// What else a page prints: copies (Original, Duplicate…) only on bills and payments given to a party; terms on bills, estimates and orders.
export const pageCopies = (page: PrintPage | 'general') => page === 'general' || ['invoice-tax','invoice','retail','delivery','estimates','orders','payments'].includes(page);
export const pageTerms = (page: PrintPage | 'general') => page === 'general' || ['invoice-tax','invoice','retail','estimates','orders'].includes(page);
// The business's logo (Settings → Business), on every page; one kept in the print settings before v1.15 until the API moves it.
export const logoOf = (c: Company) => c.logo ?? c.print?.logoImage ?? '';
export const defaultPrint = (): PrintSettings => ({ pageSize:'A4', orientation:'', perPage:1, copies:['Original'], show: [...allParts], signImage:'', signLabel:'Authorised Signatory', logoImage:'', accent:'', textSize:'', margin:'', terms:'', footer:'' });
// Documents print as their PDF; customers, products and racks print their own page or label.
export const printsPDF = (r: ERPRecord) => ['invoices','retail','estimates','orders','payments','expenses','commodities','employees','works','wages'].includes(r.kind);
export const printOf = (c: Company): PrintSettings => { const d = defaultPrint(); return { ...d, ...c.print, show: c.print?.show ?? d.show, copies: c.print?.copies?.length ? c.print.copies : d.copies }; };
// The Instant Print window of a statement (PrintOptionsDialog.svelte): its sheet (size, the way it lies, margins), copies side by
// side on one sheet (two: always landscape) and how many copies print. withPrintOptions: the company with that sheet in its print
// settings, which the statement's PDF is drawn with; the rest (details, colour, signature) stays the company's.
export interface PrintOptions extends StatementPrint { copies: number }
export const withPrintOptions = (c: Company, o: PrintOptions): Company => ({ ...c, print: { ...printOf(c), statement: { fine: o.pageSize === statementPrintOf(c).pageSize && o.margin === statementPrintOf(c).margin ? c.print?.statement?.fine : undefined, pageSize: o.pageSize, orientation: o.perPage === 2 ? 'landscape' : o.orientation, margin: o.margin, perPage: o.perPage, textSize: o.textSize || 'normal' } } });
// The statements' sheet: their own settings, else A4 portrait, normal margins, one a page; two a page always lie landscape.
export const statementPrintOf = (c: Company): StatementPrint => { const s = c.print?.statement; const perPage = s?.perPage === 2 ? 2 : 1;
 return { pageSize: s?.pageSize && (s.pageSize === 'Custom' ? s.fine?.widthMm : pageSizes.includes(s.pageSize)) ? s.pageSize : 'A4', orientation: perPage === 2 || s?.orientation === 'landscape' ? 'landscape' : '', margin: s?.margin ?? '', perPage, textSize: s?.textSize ?? '' }; };
// The text size statements print at: their own, else the invoices'.
export const statementTextOf = (c: Company): TextSize => { const t = statementPrintOf(c).textSize; return t === 'normal' ? '' : t || (printOf(c).textSize ?? ''); };
// The company as a statement is drawn: the bills' print settings (details, colour, logo, signature) on the statements' sheet.
export const statementSheet = (c: Company): Company => ({ ...c, print: { ...printOf(c), ...statementPrintOf(c), textSize: statementTextOf(c), fine: c.print?.statement?.fine ?? offSheet(c.print?.fine) } });
// Files and folders removed
// A browser signed in to your account (a session); only the main device signs out the others.
// pins: the M-Pins saved on the device, one a company (none: empty); signedOut: a device listed only because it keeps one.
// expiresAt: 60 days after it was saved (sooner when unused for 90): M-Pins are changed at least every 60 days.
export interface DevicePin { id: string; company: string; companyId: string; savedAt: string; usedAt: string; expiresAt?: string }
export interface Device { id: string; name: string; ip: string; signedInAt: string; lastSeen: string; current: boolean; main: boolean; pins?: DevicePin[]; signedOut?: boolean }
// companies: every company of the account, with the M-Pin this device keeps for it (pin; none: not on this device). canPin: this
// device can save M-Pins (a session from before devices cannot).
export interface PinPlace { id: string; name: string; main: boolean; pin?: DevicePin }
export interface Devices { devices: Device[]; mainSet: boolean; thisIsMain: boolean; email: string; canPin: boolean; companies: PinPlace[] }

// Printing (AnnexOne Desktop, the desktop app beside the printers; backend desktop.rs, desktopdata.rs)
export interface PrinterInfo {
  name: string;
  isDefault: boolean;
  status?: string;
  kind?: 'label' | 'receipt' | 'document' | 'virtual';
}

export interface DevicePortConfig {
  port: string;
  baudRate: number;
  open: boolean;
  // The device made in AnnexOne Desktop: its name and what each line of a reading is.
  name?: string;
  lines?: { field: string; label?: string }[];
  trimMode?: 'auto' | 'slice' | 'regex' | 'prefix_suffix';
  sliceStart?: number;
  sliceEnd?: number;
  regex?: string;
  unit?: string;
}

export interface DeviceInput {
  deviceId: string;
  deviceName?: string;
  port: string;
  rawValue: string;
  trimmedValue: string;
  numericValue?: number;
  unit?: string;
  timestamp: string;
  // A scale that sends several lines a reading: the device made in AnnexOne Desktop and each line (weight, unit weight, pieces).
  scale?: string;
  values?: { field: 'weight' | 'unitWeight' | 'pieces' | 'other'; label?: string; trimmedValue: string; numericValue?: number; unit?: string }[];
  // Read on this very computer's port and handed over by AnnexOne Desktop, not round the server (scale.svelte.ts).
  local?: boolean;
}

// Print always opens this browser's print dialog. Instant Print sends the document to AnnexOne Desktop on the company's printing
// computer, which prints it at once: the very PDF this app builds, or for products their tag or barcode label. Each kind has its
// computer and printer (Settings → Printing & I/O Devices); blank: the default computer and its default printer.
export type PrintDoc = 'invoice' | 'payment' | 'statement' | 'label';
export interface PrintRoute { deviceId: string; printer: string }
export type PrintRoutes = Record<PrintDoc, PrintRoute>;
export const printDocs: PrintDoc[] = ['invoice', 'payment', 'statement', 'label'];
export const printRoutesOf = (c: Company | null | undefined): PrintRoutes => Object.fromEntries(printDocs.map(d => [d, { deviceId: c?.printRoutes?.[d]?.deviceId ?? '', printer: c?.printRoutes?.[d]?.printer ?? '' }])) as PrintRoutes;
// The kind a record instant-prints as: payments, statements (customers, employees), labels (products, racks), else a document.
export const printDocOf = (kind: string): PrintDoc => kind === 'payments' ? 'payment' : kind === 'customers' || kind === 'employees' ? 'statement' : kind === 'products' || kind === 'racks' ? 'label' : 'invoice';
// The API's built-in product barcode label (Code 128 of the product's QR code value), what Instant print barcode prints.
export const productBarcodeLayout = 'preset-product-barcode-50x25';

// A computer running AnnexOne Desktop. userName signed it in at signedInAt; connected: it still holds its printer
// token (signed out: false); online: its live stream is open now.
export interface PrintingDevice {
  id: string;
  name: string;
  hostname: string;
  os: string;
  ip: string;
  version: string;
  printers: PrinterInfo[];
  defaultPrinter: string;
  isDefault: boolean;
  ports?: string[];
  portConfig?: DevicePortConfig;
  lastInput?: DeviceInput;
  userId?: string;
  userName?: string;
  signedInAt?: string;
  connected: boolean;
  online: boolean;
  lastSeen?: string;
  createdAt?: string;
}

// POST /printing/jobs: a product label layout (layoutId) filled from a product, or ready content (above all a PDF, base64).
export interface PrintJobPayload {
  deviceId?: string;
  printer?: string;
  printerName?: string;
  type?: 'layout' | 'html' | 'text' | 'receipt' | 'image' | 'pdf' | 'raw';
  title?: string;
  autoPrint?: boolean;
  copies?: number;
  page?: { size?: string; width?: number; height?: number; orientation?: string; margins?: { top: number; right: number; bottom: number; left: number } };
  content?: string;
  url?: string;
  base64?: string;
  data?: Record<string, unknown>;
  layoutId?: string;
  layoutType?: string;
  record?: { kind: string; id: string };
  // The page runs in AnnexOne Desktop and prints on this computer: the API fills the layout and answers the job, sending it nowhere.
  local?: boolean;
}
// What the sign-in page of a device with M-Pins learns: whose they are, and the companies they open (the one worked in last first).
// expiresAt: when the M-Pin stops opening unless changed first (60 days after it was set). expired: this device's M-Pins expired.
export interface PinCompany { id: string; name: string; main: boolean; expiresAt?: string }
export interface PinStatus { set: boolean; name?: string; companies?: PinCompany[]; expired?: boolean }
// A backup of the whole database (whole), or, made before backups held it all, of one company (company: its name). part is files when it
// holds the uploaded files alone, with AnnexOne Desktop's installers; s3 is set when it is kept in the S3 bucket. An uploaded one has the day
// its zip was made (madeAt); createdAt is when it was uploaded. backAt is when it was last put back here.
export interface Backup { id: string; whole: boolean; part?: 'files'; s3?: string; company?: string; status: 'running'|'ready'|'failed'; auto: boolean; size: number; counts: Record<string,number>; error?: string; createdAt: string; madeAt?: string; backAt?: string; createdByName: string }
export interface Audit { id: string; actor: string; actorId?: string; actorEmail?: string; actorRole?: string; entity?: string; action: string; recordId: string; detail: string; at: string; ip?: string; changes?: { field: string; before: unknown; after: unknown }[]; master?: boolean; ms?: number; waitMs?: number; method?: string; path?: string }
// One request to the API (the request log, v1.72): who sent it, what it asked, how it ended and how long it took (ms).
// waitMs: how much of that went by before all of the request had come over the internet, so a slow line is told from a slow server.
export interface RequestLog { id: string; at: string; actor?: string; actorId?: string; actorRole?: string; method: string; path: string; route?: string; status: number; ms: number; waitMs?: number; ip?: string; userAgent?: string; requestId?: string }
// A latency as people read it: milliseconds under a second, else seconds.
export const latency = (ms?: number) => ms === undefined || ms === null ? '—' : ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(ms < 10000 ? 2 : 1)} s`;
export interface Workspace { records: ERPRecord[]; team: User[] }
export const businessTypes = ['Retailer','Wholesaler','Manufacturer','Refiner','Trader','Other'];
// Who a customer record is to the business. Mirrors the API's partyTypes; the API keeps both as blank.
export type PartyType = '' | 'customer' | 'vendor' | 'both';
export const partyTypeLabels: Record<'customer'|'vendor'|'both', string> = { customer: 'Customer', vendor: 'Vendor', both: 'Both' };
export const partyTypeOf = (r: Pick<ERPRecord,'partyType'>): 'customer'|'vendor'|'both' => r.partyType === 'customer' || r.partyType === 'vendor' ? r.partyType : 'both';
// Whether a party is offered when a bill or payment needs a customer (sales, money received) or a vendor (purchases, money paid).
export const plays = (r: Pick<ERPRecord,'partyType'>, role: 'customer'|'vendor') => { const t = partyTypeOf(r); return t === 'both' || t === role; };
export const indianStates = ['Andhra Pradesh','Arunachal Pradesh','Assam','Bihar','Chhattisgarh','Goa','Gujarat','Haryana','Himachal Pradesh','Jharkhand','Karnataka','Kerala','Madhya Pradesh','Maharashtra','Manipur','Meghalaya','Mizoram','Nagaland','Odisha','Punjab','Rajasthan','Sikkim','Tamil Nadu','Telangana','Tripura','Uttar Pradesh','Uttarakhand','West Bengal','Andaman And Nicobar Islands','Chandigarh','Dadra And Nagar Haveli And Daman And Diu','Delhi','Jammu And Kashmir','Ladakh','Lakshadweep','Puducherry'];
// A state as the list writes it, matched without regard to case or extra spaces; '' for one not on it. Mirrors the API's stateOf.
export const stateOf = (v: string) => { const t = (v ?? '').trim().replace(/\s+/g, ' ').toLowerCase(); return indianStates.find(x => x.toLowerCase() === t) ?? ''; };
export const kinds: Kind[] = ['customers','products','racks','invoices','retail','estimates','payments','orders','expenses','commodities','employees','works','wages'];
// Formatters are made once and reused: making one costs far more than formatting with it, and a long list, statement or PDF
// formats thousands of figures.
const moneyFormat = new Intl.NumberFormat('en-IN', { style: 'currency', currency: 'INR', minimumFractionDigits: 2, maximumFractionDigits: 2 });
export const money = (paise: number) => moneyFormat.format(paise / 100);
const rateFormat3 = new Intl.NumberFormat('en-IN', { style: 'currency', currency: 'INR', minimumFractionDigits: 3, maximumFractionDigits: 3 });
export const rateMilliOf = (paise = 0, milli = 0) => milli || paise * 10;
export const rateToMilli = (rupees: number | undefined) => Math.round((rupees || 0) * 1000);
// The paise may come with a tenth of their own (the rates the form of a work is filled in with, 425.2), which reads as well.
export const rateRupees = (paise = 0, milli = 0) => Math.round(rateMilliOf(paise, milli)) / 1000;
export const rateSplit = (rupees: number | undefined) => { const m = Math.round((rupees || 0) * 1000); return { paise: Math.round(m / 10), milli: m % 10 ? m : 0 }; };
export const moneyRate = (paise = 0, milli = 0) => { const m = rateMilliOf(paise, milli); return m % 10 ? rateFormat3.format(m / 1000) : money(m / 10); };
// Weights show the decimals and unit of the metal the app works in (Settings.metals), set by setWeightFormat when the company or metal changes.
// weightNumber is always grams (inputs and PDFs); grams() shows the metal's unit, g or kg.
const decimalFormat = (d: number) => new Intl.NumberFormat('en-IN', { minimumFractionDigits: d, maximumFractionDigits: d });
let weightUnit: 'g'|'kg' = 'g', weightFormat = decimalFormat(3);
// A bag's weight shows every decimal it was weighed to, down to the milligram, however few the metal's weights show: a 5.5 g bag
// of a metal shown in whole grams reads 5.5, not 6.
const bagFormat = (d: number, most: number) => new Intl.NumberFormat('en-IN', { minimumFractionDigits: Math.min(d || 0, most), maximumFractionDigits: most });
let bagFormats = { g: bagFormat(3, 3), kg: bagFormat(3, 6) };
export const setWeightFormat = (m: Pick<MetalSetting,'decimals'|'unit'>) => { weightUnit = m.unit; weightFormat = decimalFormat(m.decimals); bagFormats = { g: bagFormat(m.decimals, 3), kg: bagFormat(m.decimals, 6) }; };
// Fine is kept to the decimals a metal's weights show (Settings → Metal and weights): 3 decimals of a gram is 1 mg, 0 decimals
// of a gram 1 g, 0 decimals of a kg 1 kg. Bills and payments round each line's and row's fine to it, so what they show adds up
// to their totals and to the balance. Mirrors the API's fineStep and roundFine; setFineSteps keeps the company's.
export const fineStepOf = (m: Pick<MetalSetting,'decimals'|'unit'>) => (m.unit === 'kg' ? 1_000_000 : 1000) / 10 ** Math.min(3, Math.max(0, m.decimals || 0));
let fineSteps: Record<string, number> = {};
let gramFineSteps: Record<string, number> = {};
export const setFineSteps = (s: Settings) => {
 fineSteps = Object.fromEntries(s.metals.map(m => [m.name, fineStepOf(m)]));
 gramFineSteps = Object.fromEntries(s.metals.map(m => [m.name, fineStepOf({ unit: 'g', decimals: m.decimals })]));
};
export const fineStep = (metal?: string) => (metal && fineSteps[metal]) || 1;
export const gramFineStep = (metal?: string) => (metal && gramFineSteps[metal]) || 1;
export const roundFine = (mg: number, step: number) => step <= 1 ? mg : Math.sign(mg) * Math.round(Math.abs(mg) / step) * step;
const fixed = (n: number) => weightFormat.format(n);
export const weightNumber = (mg: number) => fixed(mg / 1000);
export const grams = (mg: number) => weightUnit === 'kg' ? `${fixed(mg / 1000000)} kg` : `${weightNumber(mg)} g`;
// A bill's weight lines (weight, bags, net, fine) are typed and shown in their metal's unit (Settings → Metals: g or kg), and their
// labour rate by weight is per that unit too: weight in g and ₹ a gram, or weight in kg and ₹ a kg. Records keep milligrams and the
// rate in paise a kg whatever the unit. Retail and With Tax lines are priced by the gram and stay in grams.
export type WeightUnit = 'g' | 'kg';
// The unit of the metal the app is in now (setWeightFormat).
export const shownUnit = (): WeightUnit => weightUnit;
export const unitOf = (s: Settings, metal: string): WeightUnit => metalSetting(s, metal).unit === 'kg' ? 'kg' : 'g';
export const mgPer = (u: WeightUnit) => u === 'kg' ? 1_000_000 : 1000;
// A weight as a number in unit u, for an input, and a typed number back to milligrams.
export const toUnit = (mg: number, u: WeightUnit) => mg / mgPer(u);
export const fromUnit = (v: number | undefined, u: WeightUnit) => Math.round((v || 0) * mgPer(u));
// A weight in unit u with the company's decimals, without the unit (a table names it in its head), and with it.
export const weightIn = (mg: number, u: WeightUnit) => fixed(mg / mgPer(u));
export const unitWeight = (mg: number, u: WeightUnit) => `${weightIn(mg, u)} ${u}`;
// A bag's weight in unit u with all its decimals (bagFormats), without the unit and with it (the unit of the metal the app is in).
export const bagIn = (mg: number, u: WeightUnit) => bagFormats[u].format(mg / mgPer(u));
export const bagWeight = (mg: number, u: WeightUnit = weightUnit) => `${bagIn(mg, u)} ${u}`;
// The smallest step an input in unit u takes: a milligram.
export const unitStep = (u: WeightUnit) => u === 'kg' ? 0.000001 : 0.001;
// Labour by weight: kept in paise a kg; in rupees per unit u for an input, and back.
export const rateToUnit = (paisePerKg: number, u: WeightUnit) => paisePerKg / (u === 'kg' ? 100 : 100_000);
export const rateFromUnit = (rupees: number | undefined, u: WeightUnit) => Math.round((rupees || 0) * (u === 'kg' ? 100 : 100_000));
const unitRateFormat = new Intl.NumberFormat('en-IN', { style: 'currency', currency: 'INR', minimumFractionDigits: 2, maximumFractionDigits: 4 });
const unitRateNumber = new Intl.NumberFormat('en-IN', { minimumFractionDigits: 2, maximumFractionDigits: 4 });
// "₹150.00 / kg" or "₹0.15 / g": a gram's rate can be a fraction of a paisa, so up to 4 decimals show.
export const unitRate = (paisePerKg: number, u: WeightUnit) => `${unitRateFormat.format(rateToUnit(paisePerKg, u))} / ${u}`;
export const unitRateText = (paisePerKg: number, u: WeightUnit) => unitRateNumber.format(rateToUnit(paisePerKg, u));
// A rate kept by the gram (a product's, a With Tax or retail line's, a work's) in paise per the unit it is read in. A kg's is made
// from the thousandths of a rupee the rate may hold: ₹74.125 a gram reads ₹74,125.00 a kg, as it was typed, not ₹74,130.00.
export const gramRatePaise = (u: WeightUnit, paise = 0, milli = 0) => u === 'kg' ? rateMilliOf(paise, milli) * 100 : paise;
/** The same rate in words, without its unit, as it was typed: "₹4.252" a gram is "₹4,252.00" a kg. */
export const gramRateText = (u: WeightUnit, paise = 0, milli = 0) => u === 'kg' ? money(gramRatePaise(u, paise, milli)) : moneyRate(paise, milli);
// A fine cut row's rate a kg, in paise: its own when typed a kg, else its gram's rate × 1000, with the third decimal that may have.
export const cutKgPaise = (p: Pick<PayPart,'ratePaise'|'rateMilli'|'rateKgPaise'>) => p.rateKgPaise || gramRatePaise('kg', p.ratePaise, p.rateMilli);
// A stock check's difference (weighed − computer): +2.000 g means more metal than the computer shows.
export const signedGrams = (mg: number) => `${mg > 0 ? '+' : mg < 0 ? '-' : ''}${grams(Math.abs(mg))}`;
const percentFormat = new Intl.NumberFormat('en-IN', { maximumFractionDigits: 2 });
export const percent = (bps: number) => `${percentFormat.format(bps / 100)}%`;
const todayFormat = new Intl.DateTimeFormat('en-CA', {timeZone:'Asia/Kolkata', year:'numeric', month:'2-digit', day:'2-digit'});
export const today = () => todayFormat.format(new Date());
const dateFormat = new Intl.DateTimeFormat('en-IN', {day:'2-digit',month:'short',year:'numeric'});
export const dateLabel = (date: string) => date ? dateFormat.format(new Date(date.slice(0,10)+'T12:00:00')) : '—';
// crypto.randomUUID only exists on HTTPS or localhost; phones on the LAN use plain HTTP.
export const uid = () => typeof crypto.randomUUID === 'function' ? crypto.randomUUID() : '10000000-1000-4000-8000-100000000000'.replace(/[018]/g, c => (Number(c) ^ crypto.getRandomValues(new Uint8Array(1))[0] & 15 >> Number(c) / 4).toString(16));
// small: the photo's small copy, for lists (the API sends the photo itself when it has none).
export const imageSrc = (image: string, small = false) => image.startsWith('data:') ? image : `/api/images/${image}${small ? '?size=thumb' : ''}`;
// The API sends no save times. Lists arrive newest first and the workspace keeps that order (a new record goes to the front),
// so a stable sort by date keeps the newest first among records of one day; oldestFirst turns the list round first, for sorts
// that run oldest first.
export const oldestFirst = <T,>(rows: T[]) => [...rows].reverse();
export const blankRecord = (kind: Kind): ERPRecord => ({ id:'',kind,code:'',name:'',businessName:'',email:'',phones:[],address:'',city:'',state:'',gstin:'',username:'',openingFineGoldMg:0,openingFineSilverMg:0,openingPaise:0,creditLimitPaise:0,debitLimitPaise:0,closingPaise:0,closingFineGoldMg:0,closingFineSilverMg:0,category:'',group:'',metal:'',purity:'',hsn:'',qrCode:'',images:[],saleRatePaise:0,purchaseRatePaise:0,saleWastageBps:0,purchaseWastageBps:0,minStockMg:0,stocks:[],rackItems:[],minTouchBps:0,maxTouchBps:0,weightMg:0,bookMg:0,ratePaise:0,amountPaise:0,paidPaise:0,taxBps:300,customerId:'',customerName:'',invoiceId:'',paymentId:'',convertedId:'',type:kind==='invoices'||kind==='estimates'?'sales':kind==='retail'?'retail':kind==='works'?'weight':'',noTax:false,igst:false,discountPaise:0,direction:kind==='payments'?'received':kind==='commodities'?'in':'',parts:[],fineMg:0,cutFineMg:0,cutPaise:0,comments:[],method:'Bank transfer',status:'active',date:today(),dueDate:'',notes:'',lines:[] });
// API rows leave out every empty field (zero, blank, false, empty list); give every row the full shape, with zeros where a
// field is missing, not the defaults a new form starts with (GST 3%, today, Bank transfer).
const zeroRecord = (kind: Kind): ERPRecord => ({ ...blankRecord(kind), taxBps:0, method:'', status:'', date:'', direction:'', type:'' });
// The words a search finds a record by: its names, codes, phones, GSTIN, email, city, group and category.
export const searchWords = (r: ERPRecord) => [r.name, r.code, r.qrCode, r.businessName, r.customerName, r.gstin, r.email, r.username, r.city, r.group, r.category, r.purity, ...(r.phones ?? [])].join(' ').toLowerCase();
// How a record matches a search (v1.72): 0 its exact code or QR code, 1 a name starting with it, 2 every word of it
// somewhere in the record, 3 a spelling-tolerant match only. Among results as near (searchScore), the lower comes first.
export const searchRank = (r: ERPRecord, q: string) => { const t = q.trim().toLowerCase(); if (!t) return 0; if ((r.code ?? '').toLowerCase() === t || (r.qrCode ?? '').toLowerCase() === t) return 0; const words = searchWords(r); if (!t.split(/\s+/).every(p => words.includes(p))) return 3; return (r.name || r.customerName || '').toLowerCase().startsWith(t) ? 1 : 2; };
// How near a text is to a search, 0 to 1 (v1.75): a searched word the text holds counts in full, any other by the start of
// the text's nearest word, the share of its letters left unchanged (edit distance); the words' average. The API measures the
// same (search.rs, near) to choose its nearest matches, so a misspelt name still finds its record.
const editDistance = (a: string, b: string) => { let prev = Array.from({ length: b.length + 1 }, (_, j) => j); for (let i = 0; i < a.length; i++) { const cur = [i + 1]; for (let j = 0; j < b.length; j++) cur[j + 1] = Math.min(prev[j + 1] + 1, cur[j] + 1, prev[j] + (a[i] === b[j] ? 0 : 1)); prev = cur; } return prev[b.length]; };
const searchTokens = (s: string) => s.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);
export const nearness = (q: string, text: string) => { const words = searchTokens(q), hay = text.toLowerCase(), tokens = searchTokens(text); if (!words.length) return 1;
 return words.reduce((sum, w) => sum + (hay.includes(w) ? 1 : Math.max(0, ...tokens.map(t => { const cut = t.slice(0, w.length + 1); return 1 - editDistance(w, cut) / Math.max(w.length, cut.length); }))), 0) / words.length; };
// A record's nearness to a search: its exact code or QR code is 100%, else nearness over the words it is found by.
export const searchScore = (r: ERPRecord, q: string) => { const t = q.trim().toLowerCase(); if (!t || (r.code ?? '').toLowerCase() === t || (r.qrCode ?? '').toLowerCase() === t) return 1; return nearness(t, searchWords(r)); };
// Which results of a search are dimmed: those under 60% near, but never the nearest of all, which always shows in full.
export const faintScores = (scores: number[]) => { const best = scores.indexOf(Math.max(...scores)); return scores.map((s, i) => s < 0.6 && i !== best); };
// A line's bag rows. A line that holds only their total (how many bags, and the weight of them all) gets rows that add up to it, an
// even share each and the odd milligrams on the first ones, so its bags show when it is edited and still come off its weight.
export const bagsOf = (l: { bags?: Bag[] | null; bagCount?: number; bagWeightMg?: number }): Bag[] => {
 if (l.bags?.length || !l.bagCount) return (l.bags ?? []).map(b => ({ count: b.count || 0, bagWeightMg: b.bagWeightMg || 0 }));
 const total = l.bagWeightMg || 0, each = Math.floor(total / l.bagCount), odd = total % l.bagCount;
 return [{ count: odd, bagWeightMg: each + 1 }, { count: l.bagCount - odd, bagWeightMg: each }].filter(b => b.count > 0);
};
// The type of a record that names none, worked out once a kind: every record of every list that is read passes here, and most name none.
const usual: Partial<Record<Kind, string>> = {}, usualType = (kind: Kind) => usual[kind] ??= blankRecord(kind).type;
// A record read by itself (/related) leaves out the figures that are zero, in its lines, its payment rows and its balance too: without them a
// sum over the lines, or what a first bill moved (after less before), came out as no number.
const zeroLine = { productId: '', description: '', hsn: '', metal: '', touchBps: 0, weightMg: 0, bagCount: 0, bagWeightMg: 0, wastageBps: 0, fineMg: 0, pieces: 0, ratePaise: 0, taxBps: 0, amountPaise: 0, taxPaise: 0 };
const zeroPart = { amountPaise: 0, method: '', fineMg: 0, ratePaise: 0 }, zeroBalance = { beforePaise: 0, beforeFineMg: 0, afterPaise: 0, afterFineMg: 0 };
export const normalize = (r: ERPRecord): ERPRecord => ({ ...zeroRecord(r.kind), ...r, phones: r.phones ?? [], images: r.images ?? [], stocks: r.stocks ?? [], rackItems: r.rackItems ?? [], lines: (r.lines ?? []).map(l => ({ ...zeroLine, ...l, bags: bagsOf(l), netWeightMg: l.netWeightMg || l.weightMg, rateType: l.rateType || 'weight', rackId: l.rackId ?? '', rackName: l.rackName ?? '' })), comments: r.comments ?? [], type: r.type || usualType(r.kind), parts: r.parts?.length ? r.parts.map(p => ({ ...zeroPart, ...p })) : legacyParts(r), ...(r.balance ? { balance: { ...zeroBalance, ...r.balance } } : {}), ...(r.kind === 'retail' ? { customerName: r.name, type: 'retail', pays: r.pays ?? [] } : {}),
 // The API leaves an empty list out of what it stores, so it comes back as null: a marginer's group without lines, an estimate without works.
 ...(r.marginers ? { marginers: r.marginers.map(m => ({ ...m, notes: m.notes ?? '', groups: (m.groups ?? []).map(g => ({ ...g, lines: g.lines ?? [] })) })) } : {}),
 ...(r.employeeCosts ? { employeeCosts: r.employeeCosts.map(e => ({ ...e, notes: e.notes ?? '', costs: e.costs ?? [], outputs: e.outputs ?? [] })) } : {}) });
// Payments saved before rows held one total of each.
const legacyParts = (r: ERPRecord): PayPart[] => r.kind !== 'payments' ? [] : [
 ...(r.amountPaise ? [{ mode:'cash' as const, amountPaise:r.amountPaise, method:r.method||'Cash', fineMg:0, ratePaise:0 }] : []),
 ...(r.fineMg ? [{ mode:'fine' as const, amountPaise:0, method:'', fineMg:r.fineMg, ratePaise:0 }] : []),
 ...(r.cutFineMg ? [{ mode:'cut' as const, amountPaise:r.cutPaise, method:'', fineMg:r.cutFineMg, ratePaise:r.ratePaise }] : []),
];
export const statusLabels: Record<string,string> = {paid:'Paid',partial:'Part paid',issued:'Unpaid',draft:'Pending',active:'Active',open:'Open',in_progress:'In progress',ready:'Ready',completed:'Completed',recorded:'Recorded',converted:'Converted',cancelled:'Cancelled',low:'Low stock',ok:'In stock',inactive:'Inactive',over:'Over limit',near:'Near limit',running:'Running',failed:'Failed',in:'Added',out:'Removed',check:'Stock check',new:'New',accepted:'Accepted',rejected:'Rejected',paused:'Paused',expired:'Ended',working:'In progress',resolved:'Resolved',unpaid:'Awaiting payment'};
// What staff and viewers cannot read: what the company spends and pays its people. Mirrors the API's staffHidden.
// Both also need the account's plan to open the kind (hasFeature), so a list, menu or button the plan leaves out never shows.
// A custom role (Team → Roles) is written out whole, "Wax Department{storage:r,downloads:r}": what it names it opens (r looks, w also changes).
const customLevel = (role: string, area: string) => { const p = role.split('{')[1]?.replace('}', '').split(',').find(x => x.split(':')[0] === area); return p ? p.endsWith(':w') ? 2 : 1 : 0; };
export const roleLabel = (role = '') => role.split('{')[0];
export const canRead = (role: string, kind: string) => hasFeature(kindFeatures[kind] ?? '') && (role.includes('{') ? customLevel(role, kind) > 0 : (role !== 'staff' && role !== 'viewer') || !['expenses','employees','works','wages'].includes(kind));
export const canWrite = (role: string, kind: string) => hasFeature(kindFeatures[kind] ?? '') && (customLevel(role, kind) > 1 || role === 'owner' || role === 'admin' || (role === 'manager' && kind !== 'team') || (role === 'accountant' && ['customers','invoices','retail','estimates','payments','expenses','employees','works','wages'].includes(kind)) || (role === 'staff' && ['customers','estimates','orders'].includes(kind)));
export const stockTotal = (p: ERPRecord) => (p?.stocks ?? []).reduce((sum, s) => sum + s.weightMg, 0);
// Pieces held: an imitation metal's product and rack lines count them; precious ones hold none.
export const piecesOf = (rows: { pieces?: number }[]) => rows.reduce((sum, s) => sum + (s.pieces ?? 0), 0);
// "12.500 g · 4 pcs", or the weight alone when there are no pieces.
export const qtyLabel = (mg: number, pieces = 0) => pieces ? (mg ? `${grams(mg)} · ${pieces.toLocaleString('en-IN')} pcs` : `${pieces.toLocaleString('en-IN')} pcs`) : grams(mg);
// A stock or rack line as a chip: "91.6% · 12.500 g", or "12.500 g · 4 pcs" on an imitation metal, whose lines sit at touch 0.
export const stockChip = (s: Stock) => s.touchBps ? `${percent(s.touchBps)} · ${qtyLabel(s.weightMg, s.pieces)}` : qtyLabel(s.weightMg, s.pieces);
// Rack lines by the range groups of their product whose range holds their touch; lines in no group come last, as group null.
// A line in two groups (two ranges overlap, or one product in groups of one range) shows in each.
export function byRangeGroup<T extends { productId: string }>(lines: T[], touchBps: (line: T) => number, company: Company, metal: Metal) {
 const out: { productId: string; group: RangeGroup | null; lines: T[] }[] = [];
 for (const productId of new Set(lines.map(x => x.productId))) {
  const own = lines.filter(x => x.productId === productId), groups = rangesOf(company, productId, metal), all = company.rangeGroups ?? [];
  for (const group of groups) { const held = own.filter(x => inGroupRange(all, group, touchBps(x))); if (held.length) out.push({ productId, group, lines: held }); }
  const loose = own.filter(x => !groups.some(g => inGroupRange(all, g, touchBps(x))));
  if (loose.length) out.push({ productId, group: null, lines: loose });
 }
 return out;
}
// A group inside a group is one path, "Shop / Front Counter": its levels, every path a set of groups holds, and its parent.
export const groupLevels = (path: string) => path.split('/').map(x => x.trim()).filter(Boolean);
export const groupJoin = (levels: string[]) => levels.join(' / ');
export const groupParent = (path: string) => groupJoin(groupLevels(path).slice(0, -1));
export const groupPaths = (groups: string[]) => [...new Set((groups ?? []).flatMap(g => groupLevels(g || '').map((_, i, all) => groupJoin(all.slice(0, i + 1)))))].sort();
export const inGroup = (group: string, path: string) => group === path || group.startsWith(`${path} / `);
export interface GroupNode<T> { name: string; path: string; rows: T[]; all: T[]; kids: GroupNode<T>[] }
// Rows as a tree of groups: each node holds its own rows and, in all, those of every group inside it. Ungrouped rows come last, as a node without a name.
export function groupTree<T>(rows: T[], groupOf: (row: T) => string, parent = ''): GroupNode<T>[] {
 const paths = groupPaths(rows.map(groupOf)).filter(p => groupParent(p) === parent);
 const nodes = paths.map(path => ({ name: groupLevels(path).at(-1)!, path, rows: rows.filter(x => groupOf(x) === path), all: rows.filter(x => inGroup(groupOf(x), path)), kids: groupTree(rows, groupOf, path) }));
 const loose = parent ? [] : rows.filter(x => !groupOf(x));
 return loose.length ? [...nodes, { name: '', path: '', rows: loose, all: loose, kids: [] }] : nodes;
}
// What a bill offers first from a product's touches or a rack's lines: the one added last and the heaviest,
// then the next 3 by weight. sorted holds every row in that order; the first `top` of them are offered.
export function suggestTouches<T extends Stock>(rows: T[]) {
 const heavy = [...rows].sort((a, b) => b.weightMg - a.weightMg);
 const latest = rows.filter(x => x.addedAt).sort((a, b) => b.addedAt!.localeCompare(a.addedAt!))[0] as T | undefined;
 return { sorted: [...new Set(latest ? [latest, ...heavy] : heavy)], top: (latest && latest !== heavy[0] ? 2 : 1) + 3, latest, heaviest: heavy[0] as T | undefined };
}
export const touchTag = <T extends Stock>(s: ReturnType<typeof suggestTouches<T>>, x: T) => [x === s.latest && 'Latest', x === s.heaviest && 'Highest weight'].filter(Boolean).join(' · ');
// A product is low at its overall minimum or less. Touch ranges are range groups, each low on its own (lowRanges).
export const isLow = (p: ERPRecord) => p.kind === 'products' && p.minStockMg > 0 && stockTotal(p) <= p.minStockMg;
// One row per product at or below its overall minimum.
export const lowStock = (products: ERPRecord[]) => products.filter(isLow).map(p => ({ key: p.id, product: p, label: p.code, held: stockTotal(p), min: p.minStockMg }));
// Range groups (see RangeGroup).
export interface TouchRange { minTouchBps: number; maxTouchBps: number }
export const inRange = (r: TouchRange, touchBps: number) => touchBps >= r.minTouchBps && touchBps <= r.maxTouchBps;
export const rangeLabel = (r: TouchRange) => `${percent(r.minTouchBps)} – ${percent(r.maxTouchBps)}`;
// The touch a line asks for: "50% – 60%" for an order's range, else its touch.
export const touchAsked = (l: { touchBps: number; touchToBps?: number }) => l.touchToBps ? rangeLabel({ minTouchBps: l.touchBps, maxTouchBps: l.touchToBps }) : percent(l.touchBps);
// A group with a touch range of its own; one without takes its parent's, else every touch.
export const hasRange = (g: TouchRange) => g.maxTouchBps > 0;
// The groups above a group, nearest first (a stored loop stops the climb).
export function groupAncestors(groups: RangeGroup[], g: RangeGroup) {
 const out: RangeGroup[] = [];
 for (let at = groups.find(x => x.id === g.parent); at && at !== g && !out.includes(at) && out.length < 8; at = groups.find(x => x.id === at!.parent)) out.push(at);
 return out;
}
// Every group inside a group, at every level (a stored loop stops the walk).
export function groupsInside(groups: RangeGroup[], g: RangeGroup) {
 const out: RangeGroup[] = [];
 const walk = (id: string) => { for (const x of groups) if (x.parent === id && x !== g && !out.includes(x)) { out.push(x); walk(x.id); } };
 walk(g.id);
 return out;
}
// A group's products with those of every group inside it: a group inside another is part of it, so a product sits at one level of a
// branch (the API's nestProducts moves a product ticked in an inner group out of every group above it).
export const familyIds = (groups: RangeGroup[], g: RangeGroup) => [...new Set([g, ...groupsInside(groups, g)].flatMap(x => x.productIds ?? []))];
// The range a group counts: its own, else the nearest group above with one; null: every touch. Mirrors the API's groupRange.
export const groupRange = (groups: RangeGroup[], g: RangeGroup): RangeGroup | null => [g, ...groupAncestors(groups, g)].find(hasRange) ?? null;
export const inGroupRange = (groups: RangeGroup[], g: RangeGroup, touchBps: number) => { const r = groupRange(groups, g); return !r || inRange(r, touchBps); };
// A group's place among groups, "Chain / Rope 50–60".
export const groupPath = (groups: RangeGroup[], g: RangeGroup) => [...groupAncestors(groups, g)].reverse().map(x => x.name).concat(g.name).join(' / ');
// What a group counts: "50% – 60%", "50% – 60% (as Chain)" when taken from a group above it, or "Every touch".
export const groupRangeLabel = (groups: RangeGroup[], g: RangeGroup) => { const r = groupRange(groups, g); return !r ? 'Every purity' : r === g ? rangeLabel(r) : `${rangeLabel(r)} (as ${r.name})`; };
// Groups side by side: those without a range first (A to Z), then by range, the lowest first (40–50 before 50–60), a narrower one
// first when two start alike, then A to Z.
const byRange = (a: RangeGroup, b: RangeGroup) => Number(hasRange(a)) - Number(hasRange(b)) || a.minTouchBps - b.minTouchBps || a.maxTouchBps - b.maxTouchBps || a.name.localeCompare(b.name);
// The range groups a product is in; stock bought or added at a touch goes to those whose range holds it (rangesAt).
export const rangesOf = (c: Company, productId: string, metal: Metal) => (c.rangeGroups ?? []).filter(g => g.metal === metal && (g.productIds ?? []).includes(productId)).sort(byRange);
export const rangesAt = (c: Company, productId: string, metal: Metal, touchBps: number) => rangesOf(c, productId, metal).filter(g => inGroupRange(c.rangeGroups ?? [], g, touchBps));
// A product's minimum in a group: its own, else the group's for each product (0: no alert).
export const minIn = (g: RangeGroup, productId: string) => g.productMins?.[productId] ?? g.minStockMg;
// A product in a range group: its stock lines in the range, held (them added together) and its minimum there.
export interface RangeMember { product: ERPRecord; stocks: Stock[]; held: number; min: number }
// A group as shown: its place (path), depth (0 at the top), the range it counts (null: every touch), its products, held and min (its
// products added up), low (its products at their minimum or less, the most urgent first), the groups inside it (kids) and how
// many products are low in it and every group inside it (lowInside); heldAll: held with every group inside it, which is part of it.
export interface RangeView { group: RangeGroup; path: string; depth: number; range: RangeGroup | null; members: RangeMember[]; held: number; heldAll: number; min: number; low: RangeMember[]; kids: RangeView[]; lowInside: number }
// A metal's range groups as a tree: the top ones (without a parent, or whose parent is gone) side by side as byRange says, each with
// its products (A to Z, deleted ones left out), their stock lines in its range and what they hold, and the groups inside it.
// Low stock is product by product: product A at 50.50% and 52.54% holds both lines added together in a 50–60 group, checked
// against its minimum there, while its 42.50% line counts in a 40–50 group; in a group without any range every touch counts.
export function rangeTree(c: Company, records: ERPRecord[], metal: Metal): RangeView[] {
 const groups = (c?.rangeGroups ?? []).filter(g => g && g.metal === metal);
 const products = new Map((records ?? []).filter(r => r && r.kind === 'products').map(p => [p.id, p]));
 const make = (group: RangeGroup, depth: number, seen: string[]): RangeView => {
  const range = groupRange(groups, group);
  const members = (group.productIds ?? []).flatMap(id => { const product = products.get(id); if (!product) return []; const stocks = (product.stocks ?? []).filter(s => !range || inRange(range, s.touchBps)); return [{ product, stocks, held: stocks.reduce((sum, s) => sum + s.weightMg, 0), min: minIn(group, id) }]; }).sort((a, b) => (a.product?.name ?? '').localeCompare(b.product?.name ?? ''));
  const kids = groups.filter(x => x.parent === group.id && !seen.includes(x.id)).sort(byRange).map(x => make(x, depth + 1, [...seen, x.id]));
  const low = byGap(members.filter(isShort));
  const held = members.reduce((sum, m) => sum + m.held, 0);
  return { group, path: groupPath(groups, group), depth, range, members, held, heldAll: held + kids.reduce((sum, k) => sum + k.heldAll, 0), min: members.reduce((sum, m) => sum + m.min, 0), low, kids, lowInside: low.length + kids.reduce((sum, k) => sum + k.lowInside, 0) };
 };
 return groups.filter(g => !g.parent || !groups.some(x => x.id === g.parent)).sort(byRange).map(g => make(g, 0, [g.id]));
}
// The tree in reading order: each group, then the groups inside it.
export const flatViews = (tree: RangeView[]): RangeView[] => (tree ?? []).flatMap(v => [v, ...flatViews(v?.kids ?? [])]);
export const rangeViews = (c: Company, records: ERPRecord[], metal: Metal) => flatViews(rangeTree(c, records, metal));
// What a view counts, in words: "touch 50% – 60%" or "every touch".
export const viewRange = (v: RangeView) => v?.range ? `purity ${rangeLabel(v.range)}` : 'every purity';
// How urgent a low row is: the share of its minimum that is missing. Half or more is High, a fifth or more Medium, less Low.
export type Priority = 'high' | 'medium' | 'low';
export const priorityLabels: Record<Priority, string> = { high: 'High', medium: 'Medium', low: 'Low' };
export const shortShare = (held: number, min: number) => min > 0 ? Math.max(0, min - held) / min : 0;
export const priorityOf = (held: number, min: number): Priority => { const s = shortShare(held, min); return s >= 0.5 ? 'high' : s >= 0.2 ? 'medium' : 'low'; };
export const isShort = (x: { held: number; min: number }) => x && x.min > 0 && x.held <= x.min;
const priorityRank: Record<Priority, number> = { high: 0, medium: 1, low: 2 };
// The most urgent first: High before Medium before Low, then the biggest gap in grams.
const gapOrder = (a: { held: number; min: number }, b: { held: number; min: number }) => priorityRank[priorityOf(a.held, a.min)] - priorityRank[priorityOf(b.held, b.min)] || (b.min - b.held) - (a.min - a.held);
export const byGap = <T extends { held: number; min: number }>(rows: T[]) => [...(rows ?? [])].sort(gapOrder);
// Everything low in a metal for a list: products low in a range group and products at their own minimum or less, the most urgent first.
export const lowList = (c: Company, records: ERPRecord[], metal: Metal) => byGap([
 ...(rangeViews(c, records, metal) ?? []).flatMap(v => (v?.low ?? []).map(m => ({ key: `${v.group?.id ?? ''}:${m.product.id}`, name: m.product.name, label: `${v.path} · ${viewRange(v)}`, href: '/products?tab=low', held: m.held, min: m.min }))),
 ...lowStock((records ?? []).filter(r => r && r.kind === 'products' && r.metal === metal)).map(r => ({ key: r.key, name: r.product.name, label: r.label, href: '/products?tab=low', held: r.held, min: r.min }))]);
// The weight a rack counts as low at: its own (minStockMg), or the default in Settings; 0 means no alert.
export const rackLimit = (r: ERPRecord, s: Settings) => r.minStockMg || s.rackLowMg;
// A box (sold whole) and a rack counting pieces alone have no low weight. Mirrors the API's lowRack.
export const isLowRack = (r: ERPRecord, s: Settings) => r.kind === 'racks' && !r.box && r.rackQty !== 'piece' && rackLimit(r, s) > 0 && r.weightMg <= rackLimit(r, s);
// What a rack counts: weight, pieces, or both. Blank is the metal's own way: weight on a precious metal's rack, both on an imitation one's.
// A precious metal's pieces on a rack are the rack's own count; its stock is weight at a touch. Mirrors the API's rackHolds.
export type RackQty = 'weight'|'piece'|'both';
export const rackQtyLabels: Record<RackQty,string> = { weight:'Weight', piece:'Pieces', both:'Weight and pieces' };
export const rackQtyOf = (r: Pick<ERPRecord,'rackQty'>, imitation: boolean): RackQty => r.rackQty || (imitation ? 'both' : 'weight');
export const rackHolds = (r: Pick<ERPRecord,'rackQty'>, imitation: boolean) => { const q = rackQtyOf(r, imitation); return { weight: q !== 'piece', pieces: q !== 'weight' }; };
export const invoiceTypes: Record<string,string> = { sales:'Sales', retail:'Retail', purchase:'Purchase', sales_return:'Sales return', purchase_return:'Purchase return' };
// +1: the party owes us more and stock goes out; −1: the reverse. Matches the API's invoiceSign.
export const invoiceSign: Record<string,number> = { sales:1, retail:1, purchase:-1, sales_return:-1, purchase_return:1 };
// A delivery slip goes with goods handed over: a retail bill, or an invoice that takes stock out (a sale, a purchase return), with lines.
export const hasDeliverySlip = (r: Pick<ERPRecord,'kind'|'type'|'lines'>) => (r.kind === 'retail' || (r.kind === 'invoices' && invoiceSign[r.type] === 1)) && (r.lines?.length ?? 0) > 0;
export const taxLabel = (r: ERPRecord) => r.noTax ? 'Without tax' : 'With tax';
// How a bill's lines read: a retail bill, a With Tax bill (name, HSN, qty, rate, GST, amount), or the full weight, touch and bag lines.
// A General (no touch) retail bill's lines go by weight or by piece, so they read as a full bill's.
export const lineStyle = (r: Pick<ERPRecord,'type'|'lines'>) => r.type === 'retail' && r.lines.every(l => l.rateType === 'retail') ? 'retail' : r.lines.length && r.lines.every(l => l.rateType === 'qty') ? 'tax' : 'full';
// A payment's rows: cash, fine metal, and fine cuts that turn fine into an amount.
export const payModes: Record<PayPart['mode'],string> = { cash:'Cash', fine:'Fine', cut:'Fine cut' };
// The fine of a weight at a touch, rounded to the milligram as the API does: 10 g at 91.6% is 9.160 g. A minus weight (given back)
// rounds as its plus does.
export const halfAway = (n: number) => Math.sign(n) * Math.round(Math.abs(n));
export const fineFrom = (weightMg: number, touchBps: number) => halfAway(weightMg * touchBps / 10000);
// unit: what a fine cut's rate reads per.
export const partLabel = (p: PayPart, metal: string, unit: WeightUnit = shownUnit()) => p.mode === 'cash' ? `${money(p.amountPaise)} · ${p.method}` : p.mode === 'fine' ? (p.weightMg && p.touchBps ? `${metal} ${grams(p.weightMg)} × ${percent(p.touchBps)} = ${grams(p.fineMg)} fine` : `${metal} ${grams(p.fineMg)}`) : `${p.weightMg && p.touchBps ? `${grams(p.weightMg)} × ${percent(p.touchBps)} = ` : ''}${grams(p.fineMg)} × ${unitRate(cutKgPaise(p), unit)} = ${money(p.amountPaise)}`;
export const partsOf = (r: ERPRecord) => r.parts?.length ? r.parts : legacyParts(r);
// What was paid against a bill, by method, and the change handed back at the counter.
export function billPaid(invoice: ERPRecord, records: ERPRecord[]) {
 const payments = (records ?? []).filter(x => x.kind === 'payments' && x.invoiceId === invoice.id), methods = new Map<string, number>();
 for (const p of (payments ?? []).flatMap(x => (x ? partsOf(x) : []) ?? [])) if (p?.mode === 'cash') methods.set(p.method, (methods.get(p.method) ?? 0) + (p.amountPaise ?? 0));
 return { methods: [...methods], returned: payments.reduce((s, p) => s + (p.returnPaise ?? 0), 0) };
}
// A retail bill (its own table) keeps its payments on itself: cash, UPI or card rows, the cash counter and the change, who took it.
export interface RetailPay { id: string; date: string; parts: PayPart[]; amountPaise: number; cash?: NoteCount[]; returnPaise?: number; by?: string; at: string }
export function retailPaid(bill: ERPRecord) {
 const methods = new Map<string, number>();
 for (const p of (bill?.pays ?? []).flatMap(x => x?.parts ?? [])) if (p) methods.set(p.method, (methods.get(p.method) ?? 0) + (p.amountPaise ?? 0));
 return { methods: [...methods], returned: (bill.pays ?? []).reduce((s, p) => s + (p.returnPaise ?? 0), 0) };
}
export const paymentParts = (r: ERPRecord, unit: WeightUnit = shownUnit()) => partsOf(r).map(p => ({ label: p.mode === 'cash' ? p.method : payModes[p.mode], value: partLabel(p, r.metal, unit), short: p.mode === 'cash' ? money(p.amountPaise) : p.mode === 'fine' ? `${grams(p.fineMg)} fine` : `${money(p.amountPaise)} cut` }));
// The app works in one metal at a time (the header switch); each metal is a book of its own, so a new metal starts empty.
// These kinds belong to one metal; a customer belongs to each metal in its metals (made in one, joining another with a bill of it),
// and its amount and fine are kept per metal.
// Gold, Silver, or a metal the company added in Settings (Brass…).
export type Metal = string;
export const metalKinds: Kind[] = ['products','racks','invoices','retail','estimates','orders','payments','commodities','expenses','employees','works','wages'];
export const metalsOfRecord = (r: ERPRecord): Metal[] => r.kind === 'customers' ? r.metals ?? [] : metalKinds.includes(r.kind) && r.metal ? [r.metal] : [];
export const inMetal = (r: ERPRecord, metal: Metal) => r.kind === 'customers' ? !!r.metals?.includes(metal) : isSelfEmployee(r) ? true : !metalKinds.includes(r.kind) || r.metal === metal;
// A customer's opening or closing fine in one metal.
export const fineOf = (c: Pick<ERPRecord,'openingFineGoldMg'|'openingFineSilverMg'|'closingFineGoldMg'|'closingFineSilverMg'|'openingFine'|'closingFine'>, metal: string, opening = false) => metal === 'Silver' ? (opening ? c.openingFineSilverMg : c.closingFineSilverMg) : metal === 'Gold' ? (opening ? c.openingFineGoldMg : c.closingFineGoldMg) : ((opening ? c.openingFine : c.closingFine)?.[metal] ?? 0);
// A party's opening or closing amount: a customer's in one metal, an employee's (no metal) as it is.
export const amountOf = (c: Pick<ERPRecord,'kind'|'openingPaise'|'closingPaise'|'openingAmounts'|'closingAmounts'>, metal: string, opening = false) => c.kind === 'customers' ? ((opening ? c.openingAmounts : c.closingAmounts)?.[metal] ?? 0) : opening ? c.openingPaise : c.closingPaise;
// The company's metal stock of one metal.
export const metalStock = (c: Company, metal: string) => (metal === 'Gold' ? c.goldMg : metal === 'Silver' ? c.silverMg : c.metalsMg?.[metal]) ?? 0;
export type LineInput = Pick<Line, 'touchBps'|'weightMg'|'bags'|'wastageBps'|'rateType'|'pieces'|'ratePaise'|'rateMilli'|'stockTouchBps'|'fineRatePaise'|'fineRateMilli'|'retailUnit'|'tests'|'stockPlusBps'> & { rackId?: string; rackName?: string; hsn?: string; taxBps?: number; description?: string; metal?: Metal };
// Retail: what one gram costs before labour, and a line's labour. Mirrors the API's retailRateMilli.
export const retailRateMilli = (l: Pick<Line,'fineRatePaise'|'fineRateMilli'|'touchBps'|'wastageBps'>) => !l.touchBps ? 0 : Math.round(rateMilliOf(l.fineRatePaise, l.fineRateMilli) * (l.touchBps + l.wastageBps) / 10000);
export const retailRate = (l: Pick<Line,'fineRatePaise'|'fineRateMilli'|'touchBps'|'wastageBps'>) => Math.round(retailRateMilli(l) / 10);
// Its rate: labour a gram, a piece, or a fixed price a piece (retailUnit); and the metal's value, none on a fixed price.
export const retailLabour = (l: Pick<Line,'netWeightMg'|'ratePaise'|'rateMilli'> & { retailUnit?: RetailUnit; pieces?: number }) => l.retailUnit === 'pc' || l.retailUnit === 'fixed' ? Math.round((l.pieces ?? 0) * rateMilliOf(l.ratePaise, l.rateMilli) / 10) : Math.round(l.netWeightMg * rateMilliOf(l.ratePaise, l.rateMilli) / 10000);
export const retailMetal = (l: Pick<Line,'netWeightMg'|'fineRatePaise'|'fineRateMilli'|'touchBps'|'wastageBps'> & { retailUnit?: RetailUnit }) => l.retailUnit === 'fixed' ? 0 : Math.round(l.netWeightMg * retailRateMilli(l) / 10000);
export const retailUnitLabel = (u?: RetailUnit) => u === 'pc' ? 'piece' : u === 'fixed' ? 'piece, fixed' : 'g';
// What a line's samples for touch weigh: all of them, or only those taken before (true) or after (false) the bill's weight.
export const samplesMg = (l: { tests?: TouchTest[] | null }, before?: boolean) => (l.tests ?? []).reduce((s, t) => s + (before === undefined || !!t.before === before ? t.weightMg : 0), 0);
// The samples of a line that are waited for.
export const samplesOut = (l: { tests?: TouchTest[] | null }) => (l.tests ?? []).filter(t => !t.done).length;
// Mirrors the API's Line::in_stock: what a line moves in stock when it bills net. Goods that go out take every sample with them, and goods
// that come in bring what the samples left; those taken before the bill's weight are out of net already.
export const inStockMg = (l: { tests?: TouchTest[] | null }, netMg: number, out: boolean) => out ? netMg + samplesMg(l) : Math.max(0, netMg - samplesMg(l, false));
// Mirrors the API's sumBags and priceLine: bag weight = Σ bags × bag weight, deducted from the weight, as are samples for touch
// taken before it; net = weight − bag weight; a line with no touch yet has no fine; fine = net × (touch + wastage), to the metal's decimals (roundFine);
// amount = net × labour rate per kg, or pieces × rate per piece; With Tax and retail lines as Line says; tax from the product's slab.
export function priceLine(p: Partial<ERPRecord> | null | undefined, input: LineInput): Line {
 const bags = input.bags ?? [];
 const weightMg = input.weightMg;
 const bagCount = bags.reduce((s, b) => s + b.count, 0);
 const bagWeightMg = bags.reduce((s, b) => s + b.count * b.bagWeightMg, 0);
 const netWeightMg = weightMg - bagWeightMg - samplesMg(input, true);
 const rupees = input.rateType === 'qty' || input.rateType === 'retail';
 const metalKey = p?.metal || input.metal;
 const fineMg = rupees || !input.touchBps ? 0 : roundFine(Math.round(netWeightMg * (input.touchBps + input.wastageBps) / 10000), fineStep(metalKey));
 const calcWeightMg = roundFine(netWeightMg, rupees ? gramFineStep(metalKey) : fineStep(metalKey));
 const rm = rateMilliOf(input.ratePaise, input.rateMilli);
 const amountPaise = input.rateType === 'retail' ? retailMetal({ ...input, netWeightMg: calcWeightMg }) + retailLabour({ netWeightMg: calcWeightMg, ratePaise: input.ratePaise, rateMilli: input.rateMilli, retailUnit: input.retailUnit, pieces: input.pieces })
  : input.rateType === 'qty' ? (netWeightMg === 0 && input.pieces > 0 ? Math.round(input.pieces * rm / 10) : Math.round(calcWeightMg * rm / 10000))
  : input.rateType === 'piece' ? Math.round(input.pieces * rm / 10) : Math.round(calcWeightMg * rm / 10000000);
 const [hsn, taxBps] = input.rateType === 'qty' ? [input.hsn ?? p?.hsn ?? '', input.taxBps ?? p?.taxBps ?? 0] : [p?.hsn ?? input.hsn ?? '', p?.taxBps ?? input.taxBps ?? 0];
 return { ...input, rackId: input.rackId ?? '', rackName: input.rackName ?? '', bags, weightMg, bagCount, bagWeightMg, productId: p?.id ?? '', description: p?.name ?? input.description ?? '', hsn, metal: p?.metal ?? input.metal ?? ('' as Metal), netWeightMg, fineMg, taxBps, amountPaise, taxPaise: Math.round(amountPaise * taxBps / 10000) };
}
// Mirrors the API's shareDiscount: a bill's discount over its lines by amount, the last taking the rounding.
export function discountShares(lines: Pick<Line,'amountPaise'>[], discount: number) {
 const subtotal = lines.reduce((s, l) => s + l.amountPaise, 0);
 let left = discount;
 return lines.map((l, i) => { const share = i < lines.length - 1 ? Math.round(l.amountPaise * discount / Math.max(subtotal, 1)) : left; left -= share; return Math.min(share, l.amountPaise); });
}
// Mirrors the API's interState: outside the company's state a bill charges IGST, inside it CGST and SGST.
export const interState = (c: Company, party: ERPRecord) => c.gstin?.length === 15 && party.gstin?.length === 15 ? c.gstin.slice(0, 2) !== party.gstin.slice(0, 2) : !!c.state && !!party.state && c.state.toLowerCase() !== party.state.toLowerCase();
// Mirrors the API's priceLines: IGST is the whole slab; CGST and SGST are each half of it, in equal rupees.
export const lineTax = (l: Pick<Line,'amountPaise'|'taxBps'>, igst: boolean) => igst ? Math.round(l.amountPaise * l.taxBps / 10000) : 2 * Math.round(l.amountPaise * l.taxBps / 20000);
// A bill's tax by slab, from its lines' taxPaise: one IGST row, or a CGST and an SGST row.
export function gstRows(lines: Line[], igst: boolean) {
 const slabs = new Map<number, number>();
 for (const l of lines) if (l.taxPaise) slabs.set(l.taxBps, (slabs.get(l.taxBps) ?? 0) + l.taxPaise);
 return [...slabs].flatMap(([bps, paise]) => igst ? [{ label: `IGST ${percent(bps)}`, paise }] : [{ label: `CGST ${percent(bps / 2)}`, paise: Math.round(paise / 2) }, { label: `SGST ${percent(bps / 2)}`, paise: paise - Math.round(paise / 2) }]);
}
export const bagsLabel = (l: Line) => l.bagCount ? `${l.bagCount} bag${l.bagCount > 1 ? 's' : ''} · ${bagWeight(l.bagWeightMg)}` : '—';
// Balances are positive when the party owes us: receivable; negative when we owe them: payable.
// A customer's limits in one metal: the amount limits (₹, shared by every metal) and that metal's fine limits; 0 is none.
// A customer has credit limits only (what they may owe you) and a vendor debit limits only (what you may owe them); both has the two.
// A limit saved before the type was changed stays stored but counts for nothing. Matches the API's limit_state (pages.rs).
export const limitsOf = (c: Pick<ERPRecord,'partyType'|'creditLimitPaise'|'debitLimitPaise'|'creditFineMg'|'debitFineMg'>, metal: string) => { const credit = plays(c, 'customer'), debit = plays(c, 'vendor'); return { creditPaise: credit && c.creditLimitPaise || 0, debitPaise: debit && c.debitLimitPaise || 0, creditFineMg: credit && c.creditFineMg?.[metal] || 0, debitFineMg: debit && c.debitFineMg?.[metal] || 0 }; };
// The heading of a party's limits, by its type.
export const limitsTitle = (r: Pick<ERPRecord,'partyType'>) => ({ customer: 'Credit limit', vendor: 'Debit limit', both: 'Credit and debit limits' })[partyTypeOf(r)];
// One limit of a party in a metal: what counts against it (a positive balance is owed to you, credit; a negative one you owe,
// debit), the room left under it (less than none once it is passed) and how full it is, in percent.
export interface LimitUse { of: 'credit' | 'debit' | 'credit fine' | 'debit fine'; used: number; limit: number; left: number; pct: number }
// A party's limits at a balance, the fullest first.
export function limitUses(c: Parameters<typeof limitsOf>[0], metal: string, paise: number, fineMg: number): LimitUse[] {
 const l = limitsOf(c, metal), use = (of: LimitUse['of'], used: number, limit: number): LimitUse[] => limit > 0 ? [{ of, used: Math.max(0, used), limit, left: limit - Math.max(0, used), pct: Math.max(0, used) * 100 / limit }] : [];
 return [...use('credit', paise, l.creditPaise), ...use('debit', -paise, l.debitPaise), ...use('credit fine', fineMg, l.creditFineMg), ...use('debit fine', -fineMg, l.debitFineMg)].sort((a, b) => b.pct - a.pct);
}
// Over: past a limit. Near: four fifths of one is used, which is said while there is still room to act. Matches the API's limit_state (pages.rs).
export const limitState = (uses: LimitUse[]): 'over' | 'near' | 'active' => uses.some(u => u.left < 0) ? 'over' : uses.some(u => u.pct >= 80) ? 'near' : 'active';
export const limitNames: Record<LimitUse['of'], string> = { credit: 'Credit limit', debit: 'Debit limit', 'credit fine': 'Credit fine limit', 'debit fine': 'Debit fine limit' };
// The room left under a limit, in words: "₹80,000 left", "Over by 12.500 g".
export const limitRoom = (u: LimitUse) => { const f = u.of.endsWith('fine') ? grams : money; return u.left < 0 ? `Over by ${f(-u.left)}` : `${f(u.left)} left`; };
export const owed = (v: number, format: (n: number) => string) => v > 0 ? `${format(v)} receivable` : v < 0 ? `${format(-v)} payable` : 'Nil';
// The colour of a balance owed (owed): receivable (they owe you) bright green, payable (you owe them) bright red, nil plain.
export const owedTone = (v: number) => v > 0 ? 'text-green-600' : v < 0 ? 'text-red-600' : '';
// The word under a balance owed when it shows as two lines (Owed.svelte): the amount on top, then Receivable or Payable.
export const owedWord = (v: number) => v > 0 ? 'Receivable' : v < 0 ? 'Payable' : '';
// Fine totals per metal, for invoice totals and balances.
export const fineByMetal = (lines: Line[]) => lines.reduce<Record<string,number>>((t, l) => (t[l.metal] = (t[l.metal] ?? 0) + l.fineMg, t), {});
// "Gold 1.000 g · Silver 2.000 g", leaving out metals with no fine.
export const fineLabel = (lines: Line[]) => Object.entries(fineByMetal(lines)).filter(([, mg]) => mg).map(([m, mg]) => `${m} ${grams(mg)}`).join(' · ');
// A bill's fine in its own metal.
export const docFine = (r: ERPRecord) => fineByMetal(r.lines)[r.metal] ?? 0;
// Every record can be edited and deleted; the API reverses what a posted one (an issued invoice, a payment)
// changed and posts the corrected one. These say why not, or '' when it can.
export const editLock = (r: ERPRecord) => isCommission(r) ? 'An affiliate commission follows its bill or work: change that instead' : r.kind === 'invoices' && r.paidPaise > 0 ? 'Payments are set against this invoice: edit or delete those payments first' : r.kind === 'retail' && r.pays?.length ? 'Payments are taken on this bill: take them back first' : '';
// Mirrors the API's canSoftDelete; customers and products used by documents are kept too (the API says so).
export const deleteLock = (r: ERPRecord) => editLock(r) || (isSelfEmployee(r) ? 'Self (Company) is a built-in default employee and cannot be deleted' : r.kind === 'commodities' && r.paymentId ? 'Made by a fine payment: edit or delete that payment instead' : '');
export const canEdit = (r: ERPRecord) => !editLock(r);
export const canDelete = (r: ERPRecord) => !deleteLock(r);
// Issued invoices and payments changed stock and balances, which editing or deleting reverses.
export const isPosted = (r: ERPRecord) => (r.kind === 'invoices' && r.status !== 'draft') || r.kind === 'payments';
// Expenses & Incomes (kind expenses): direction 'income' is money that came in, else money spent.
export const expenseCategories = ['Rent', 'Salaries', 'Supplies', 'Utilities', 'Transport', 'Other'];
export const incomeCategories = ['Sales', 'Services', 'Interest', 'Commission', 'Rent received', 'Refund', 'Other'];
export const kindLabels: Record<Kind,{one:string;many:string}> = { retail:{one:'Retail invoice',many:'Retail invoices'}, customers:{one:'Customer',many:'Customers'}, products:{one:'Product',many:'Products'}, racks:{one:'Rack',many:'Racks'}, invoices:{one:'Invoice',many:'Invoices'}, estimates:{one:'Estimate',many:'Estimates'}, payments:{one:'Payment',many:'Payments'}, orders:{one:'Order',many:'Orders'}, expenses:{one:'Expense or income',many:'Expenses & Incomes'}, commodities:{one:'Metal stock entry',many:'Metal stock'}, employees:{one:'Employee',many:'Employees'}, works:{one:'Work',many:'Works'}, wages:{one:'Work payment',many:'Work payments'} };
// URL path of each module; metal stock reads better than its stored kind.
export const kindPath = (k: Kind) => k === 'commodities' ? 'metal-stock' : k;
export const pathKind = (p: string): Kind | undefined => p === 'metal-stock' ? 'commodities' : (kinds as string[]).includes(p) && p !== 'commodities' ? p as Kind : undefined;
// A label's paper and the clear margin kept inside its edges, in millimetres.
export interface LabelSize { w: number; h: number; m: number }
// A rack label this big also lists what is on the rack; smaller ones hold only the QR code and the name.
export const fullRackLabel = (s: LabelSize) => s.w >= 90 && s.h >= 130;
export const bytes = (n: number) => n < 1024 ? `${n} B` : n < 1048576 ? `${(n/1024).toFixed(1)} KB` : n < 1073741824 ? `${(n/1048576).toFixed(1)} MB` : `${(n/1073741824).toFixed(2)} GB`;
// Product marginer (cost estimate). A product holds versions; the primary one is its answer. Lines sit in groups (Melting, Wax, Other…).
// A weight line bills qty × rate; a piece line bills pieces × qty (one piece's weight) × rate, or pieces × rate with no weight.
// qty is thousandths of its unit; rates are paise per unit, creditPaise the rate when bought on credit (0: the same). Mirrors the API's Marginer.
export type MarginUnit = 'grams'|'kgs'|'pieces'|'unit';
export const marginUnits: Record<MarginUnit,string> = { grams:'g', kgs:'kg', pieces:'pcs', unit:'unit' };
export interface MarginLine { id: string; kind: 'weight'|'piece'; name: string; pieces: number; qty: number; unit: MarginUnit; ratePaise: number; rateMilli?: number; creditPaise: number; creditMilli?: number; days: number }
export interface MarginGroup { id: string; name: string; lines: MarginLine[] }
export interface Marginer { id: string; name: string; primary: boolean; groups: MarginGroup[]; materialPaise: number; otherPaise: number; cashMarginBps: number; debitMarginBps: number; gstBps: number; piecesPerKg: number; notes: string; updatedAt: string }
// A new estimate: the three usual groups and margins of 10% cash and 18% debit, as in Annex Enterprise.
export const blankMarginer = (name: string): Marginer => ({ id: uid(), name, primary: false, groups: ['Melting','Wax','Other'].map(n => ({ id: uid(), name: n, lines: [] })), materialPaise: 0, otherPaise: 0, cashMarginBps: 1000, debitMarginBps: 1800, gstBps: 0, piecesPerKg: 0, notes: '', updatedAt: '' });
// A copy (from this product or another) with new IDs, so the two never share a line.
export const copyMarginer = (m: Marginer, name: string): Marginer => { const c: Marginer = JSON.parse(JSON.stringify(m)); return { ...c, id: uid(), name, primary: false, updatedAt: '', groups: c.groups.map(g => ({ ...g, id: uid(), lines: g.lines.map(l => ({ ...l, id: uid() })) })) }; };
// What a line bills its rate on: pieces count in thousandths, like qty.
export const marginQty = (l: MarginLine) => l.kind === 'piece' ? (l.qty ? l.pieces * l.qty / 1e6 : l.pieces / 1000) : l.qty / 1000;
export const marginLineCost = (l: MarginLine, credit = false) => Math.round(marginQty(l) * (credit && (l.creditPaise || l.creditMilli) ? rateMilliOf(l.creditPaise, l.creditMilli) : rateMilliOf(l.ratePaise, l.rateMilli)) / 10);
// A line's quantity and rate in words, for the cost sheet and its PDF: "10.000 g", "5 pcs × 1.200 g", "₹50.00 / g".
const marginNumber = (thousandths: number) => (thousandths / 1000).toLocaleString('en-IN', { maximumFractionDigits: 3 });
export const marginQtyText = (l: MarginLine) => l.kind === 'piece' ? `${marginNumber(l.pieces)} pcs${l.qty ? ` × ${marginNumber(l.qty)} ${marginUnits[l.unit]}` : ''}` : `${marginNumber(l.qty)} ${marginUnits[l.unit]}`;
export const marginRateUnit = (l: MarginLine) => l.kind === 'piece' && !l.qty ? 'pc' : marginUnits[l.unit];
// Metal a line accounts for, in milligrams; pieces and units weigh nothing.
export const marginLineMg = (l: MarginLine) => { const per = l.unit === 'grams' ? 1 : l.unit === 'kgs' ? 1000 : 0; return Math.round(per * (l.kind === 'piece' ? l.pieces * l.qty / 1000 : l.qty)); };
// The quote, worked out and never stored: cost = lines + material + other; price before GST = cost × (1 + margin); GST on top.
// The debit quote starts from the credit rates. Profit leaves GST out: it is collected for the government.
export function marginTotals(m: Marginer) {
 const groups = m.groups.map(g => ({ id: g.id, name: g.name, lines: g.lines.length, paise: g.lines.reduce((s, l) => s + marginLineCost(l), 0), creditPaise: g.lines.reduce((s, l) => s + marginLineCost(l, true), 0), mg: g.lines.reduce((s, l) => s + marginLineMg(l), 0), days: g.lines.reduce((s, l) => s + l.days, 0) }));
 const sum = (k: 'paise'|'creditPaise'|'mg'|'days') => groups.reduce((s, g) => s + g[k], 0);
 const fixed = m.materialPaise + m.otherPaise, costPaise = sum('paise') + fixed, creditCostPaise = sum('creditPaise') + fixed;
 const cashBeforeGst = Math.round(costPaise * (1 + m.cashMarginBps / 10000)), debitBeforeGst = Math.round(creditCostPaise * (1 + m.debitMarginBps / 10000));
 const cashGst = Math.round(cashBeforeGst * m.gstBps / 10000), debitGst = Math.round(debitBeforeGst * m.gstBps / 10000);
 const cashPrice = cashBeforeGst + cashGst, debitPrice = debitBeforeGst + debitGst, per = (paise: number) => m.piecesPerKg > 0 ? Math.round(paise / m.piecesPerKg) : 0;
 return { groups, linesPaise: sum('paise'), mg: sum('mg'), days: sum('days'), costPaise, creditCostPaise, cashBeforeGst, cashGst, cashPrice, cashProfit: cashBeforeGst - costPaise, debitBeforeGst, debitGst, debitPrice, debitProfit: debitBeforeGst - creditCostPaise, debitUplift: debitPrice - cashPrice, pieceCost: per(costPaise), pieceCash: per(cashPrice), pieceDebit: per(debitPrice), pieceCashBeforeGst: per(cashBeforeGst), pieceDebitBeforeGst: per(debitBeforeGst) };
}
// Every cost line priced before, by name, the latest first: typing a name fills its rate (the cost book).
export function costBook(records: ERPRecord[]) {
 const book = new Map<string, { line: MarginLine; at: string }>();
 for (const p of records) if (p.kind === 'products') for (const m of p.marginers ?? []) for (const g of m.groups) for (const l of g.lines) {
  const key = l.name.trim().toLowerCase(), was = book.get(key);
  if (key && l.ratePaise && (!was || m.updatedAt > was.at)) book.set(key, { line: l, at: m.updatedAt });
 }
 return book;
}

// Employee cost estimator: what one employee costs the company in a month and the work they give, so each gram, piece or hour of it
// has a cost and, at the rate it is charged, a profit. costs: amounts a month, a year or a day. outputs: how much of a work they do in a
// working day spent on it alone (qty, thousandths of a gram, piece or hour), its share of their working time (shareBps; none on any line
// splits the time evenly), the pay for each unit on top of the fixed pay (piece work), and the charge to a customer for each. One
// version is primary. Mirrors the API's EmployeeCost.
export type CostPer = 'month'|'year'|'day';
export type OutputUnit = 'grams'|'pieces'|'hours';
export const costPers: Record<CostPer,string> = { month:'a month', year:'a year', day:'a working day' };
export const outputUnits: Record<OutputUnit,string> = { grams:'g', pieces:'pcs', hours:'h' };
export interface CostLine { id: string; name: string; amountPaise: number; per: CostPer }
export interface EmpOutput { id: string; name: string; templateId: string; unit: OutputUnit; qty: number; shareBps: number; payPaise: number; payMilli?: number; chargePaise: number; chargeMilli?: number }
export interface EmployeeCost { id: string; name: string; primary: boolean; daysPerMonth: number; minutesPerDay: number; costs: CostLine[]; outputs: EmpOutput[]; notes: string; updatedAt: string }
// A new estimate starts with the company's working month and day (Settings) and a salary line.
export const blankEmployeeCost = (name: string, s?: Pick<Settings,'workDays'|'workMinutes'>): EmployeeCost => ({ id: uid(), name, primary: false, daysPerMonth: s?.workDays || 26, minutesPerDay: s?.workMinutes || 480, costs: [{ id: uid(), name: 'Salary', amountPaise: 0, per: 'month' }], outputs: [], notes: '', updatedAt: '' });
export const copyEmployeeCost = (e: EmployeeCost, name: string): EmployeeCost => { const c: EmployeeCost = JSON.parse(JSON.stringify(e)); return { ...c, id: uid(), name, primary: false, updatedAt: '', costs: c.costs.map(l => ({ ...l, id: uid() })), outputs: c.outputs.map(o => ({ ...o, id: uid() })) }; };
// A cost line in a month: a year's is a twelfth of it, a working day's is times the working days.
export const costPerMonth = (l: Pick<CostLine,'amountPaise'|'per'>, days: number) => l.per === 'year' ? Math.round(l.amountPaise / 12) : l.per === 'day' ? l.amountPaise * days : l.amountPaise;
// The estimate worked out, never stored. The month's fixed cost (the cost lines), then each work: its share of the time, how much of it a
// day and a month bring, what that costs (its share of the fixed cost + its piece pay), one unit's cost and, at its charge, the profit.
// Time no work takes (shares under 100%) is paid for all the same: idlePaise. profitPaise: all charges less all the employee costs.
export function employeeCostTotals(input: EmployeeCost) {
 const e = { ...input, costs: input.costs ?? [], outputs: input.outputs ?? [] }, days = Math.max(1, e.daysPerMonth), hours = Math.max(0.5, e.minutesPerDay / 60);
 const fixedPaise = e.costs.reduce((s, l) => s + costPerMonth(l, days), 0);
 const shares = e.outputs.reduce((s, o) => s + o.shareBps, 0);
 const even = shares === 0 && e.outputs.length ? 10000 / e.outputs.length : 0;
 const outputs = e.outputs.map(o => {
  const share = (shares ? o.shareBps : even) / 10000, monthQty = o.qty * days * share;
  const payPaise = Math.round(monthQty / 10000 * rateMilliOf(o.payPaise, o.payMilli)), costPaise = Math.round(fixedPaise * share) + payPaise;
  const charge = rateMilliOf(o.chargePaise, o.chargeMilli), chargePaise = Math.round(monthQty / 10000 * charge), profitPaise = charge ? chargePaise - costPaise : 0;
  return { id: o.id, share, dayQty: Math.round(o.qty * share), monthQty: Math.round(monthQty), hourQty: Math.round(o.qty / hours), payPaise, costPaise, unitCost: monthQty > 0 ? Math.round(costPaise * 1000 / monthQty) : 0, chargePaise, profitPaise, marginBps: chargePaise ? Math.round(profitPaise * 10000 / chargePaise) : 0 };
 });
 const payPaise = outputs.reduce((s, o) => s + o.payPaise, 0), monthPaise = fixedPaise + payPaise, chargePaise = outputs.reduce((s, o) => s + o.chargePaise, 0);
 const idleShare = shares && shares < 10000 ? (10000 - shares) / 10000 : !e.outputs.length ? 1 : 0;
 return { days, hours, fixedPaise, payPaise, monthPaise, yearPaise: monthPaise * 12, dayPaise: Math.round(monthPaise / days), hourPaise: Math.round(monthPaise / days / hours), shareBps: shares, evenShare: !shares && e.outputs.length > 0, idleShare, idlePaise: Math.round(fixedPaise * idleShare), outputs, chargePaise, profitPaise: chargePaise - monthPaise, marginBps: chargePaise ? Math.round((chargePaise - monthPaise) * 10000 / chargePaise) : 0 };
}
// What an employee's work entries did in the last `days` days (commissions aside), by template, else work type: the days worked, the net
// weight (the weight on a difference work), the pieces of the piece rows and what the works earned. Beside the estimate it shows how
// much work they really give.
export function employeeActuals(employee: ERPRecord, records: ERPRecord[], c: Company, days = 30, on = today()) {
 const start = new Date(Date.parse(`${on}T12:00:00Z`) - (days - 1) * 86400000).toISOString().slice(0, 10);
 const works = records.filter(r => r.kind === 'works' && r.customerId === employee.id && !isCommission(r) && r.date >= start && r.date <= on);
 type Row = { key: string; templateId: string; name: string; works: number; dates: Set<string>; mg: number; pieces: number; paise: number };
 const rows = new Map<string, Row>();
 for (const w of works) {
  const key = w.templateId || w.type, row = rows.get(key) ?? { key, templateId: w.templateId ?? '', name: workLabel(w, c), works: 0, dates: new Set<string>(), mg: 0, pieces: 0, paise: 0 };
  row.works++; row.dates.add(w.date); row.mg += w.type === 'diff' ? w.weightMg : (w.netMg || w.weightMg); row.pieces += (w.pieceRows ?? []).reduce((s, p) => s + p.pieces, 0); row.paise += w.amountPaise;
  rows.set(key, row);
 }
 return { start, end: on, span: days, days: new Set(works.map(w => w.date)).size, works: works.length, paise: works.reduce((s, w) => s + w.amountPaise, 0), rows: [...rows.values()].map(({ dates, ...r }) => ({ ...r, days: dates.size })) };
}

// Customer credit score: how many days a sales bill takes to be paid off. Payments pay the oldest bills first (₹ and fine of
// each metal apart); fine cuts turn a bill's fine into rupees; purchases and returns from the customer pay like money.
// Unpaid bills count by their age so far. Green: 30 days or less, black: up to 60, red: more.
export const creditDays = { green: 30, black: 60 };
// What the server works out for a record's page from bills and payments it does not send (related.rs): a customer's score and dues in
// each metal and how many documents a settlement would close, or what an invoice's party has paid of it.
export interface PartySum { credit: CreditScore; firstBill: string; lastBill: string; lastPayment: string; open: number; oldest: string }
export interface PageSums { metals?: Record<string, PartySum>; docs?: { invoices: number; payments: number }; settled?: { paidPaise: number; paidFineMg: number; duePaise: number; dueFineMg: number; status: 'paid' | 'partial' | 'unpaid' } }
/** A record's page as the server answers it: the record and its party whole, the records beside them cut to what shows, and sums. */
export interface RecordPage { tag: string; record: ERPRecord; related: ERPRecord[]; beside: ERPRecord[]; sums: PageSums }
export interface CreditScore { avgDays: number|null; paid: number; open: number; oldestOpenDays: number; lastInvoiceDays: number|null; tone: 'green'|'black'|'red'|'none' }
const dayCount = (from: string, to: string) => Math.max(0, Math.round((Date.parse(`${to.slice(0,10)}T12:00:00Z`) - Date.parse(`${from.slice(0,10)}T12:00:00Z`)) / 86400000));
// metal: only that metal's bills and payments count, as its balance is its own.
export function creditScore(customerId: string, records: ERPRecord[], on = today(), metal = ''): CreditScore {
 const docs = oldestFirst(records).filter(r => r.customerId === customerId && !r.is_delete && (!metal || r.metal === metal) && ((r.kind === 'invoices' && ['issued','partial','paid'].includes(r.status)) || (r.kind === 'payments' && r.status === 'completed')))
  .sort((a, b) => a.date.localeCompare(b.date) || Number(a.kind === 'payments') - Number(b.kind === 'payments'));
 type Bill = { date: string; paise: number; fine: Record<string, number> };
 const open: Bill[] = [], took: number[] = [], spare = { paise: 0, fine: {} as Record<string, number> };
 // Takes up to `left` off the oldest bills' balance (key: 'paise' or a metal); returns what is left, and calls back with each part taken.
 const pay = (left: number, get: (b: Bill) => number, set: (b: Bill, v: number) => void, took?: (b: Bill, part: number) => void) => {
  for (const b of open) { if (left <= 0) break; const part = Math.min(get(b), left); if (part > 0) { set(b, get(b) - part); left -= part; took?.(b, part); } }
  return left;
 };
 const settle = (date: string) => { for (let i = open.length - 1; i >= 0; i--) if (open[i].paise <= 0 && Object.values(open[i].fine).every(v => v <= 0)) { took.push(dayCount(open[i].date, date)); open.splice(i, 1); } };
 const credit = (date: string, paise: number, metal: string, fineMg: number) => {
  spare.paise += pay(paise, b => b.paise, (b, v) => b.paise = v);
  if (fineMg) spare.fine[metal] = (spare.fine[metal] ?? 0) + pay(fineMg, b => b.fine[metal] ?? 0, (b, v) => b.fine[metal] = v);
  settle(date);
 };
 let lastSale = '';
 for (const r of docs) {
  if (r.kind === 'invoices') {
   const sign = invoiceSign[r.type] ?? 1, fine = docFine(r);
   if (sign < 0) { credit(r.date, r.amountPaise, r.metal, fine); continue; }
   lastSale = r.date;
   // Money or fine paid ahead of the bill pays it at once.
   const usePaise = Math.min(spare.paise, r.amountPaise), useFine = Math.min(spare.fine[r.metal] ?? 0, Math.max(fine, 0));
   spare.paise -= usePaise; spare.fine[r.metal] = (spare.fine[r.metal] ?? 0) - useFine;
   open.push({ date: r.date, paise: r.amountPaise - usePaise, fine: { [r.metal]: fine - useFine } });
   settle(r.date);
  } else if (r.direction !== 'paid') {
   // A fine cut takes fine off the bills it pays and puts its rupees on those same bills.
   const rate = r.cutFineMg ? r.cutPaise / r.cutFineMg : 0;
   const leftCut = pay(r.cutFineMg, b => b.fine[r.metal] ?? 0, (b, v) => b.fine[r.metal] = v, (b, part) => b.paise += Math.round(part * rate));
   // A fine cut beyond the bills: fine paid ahead, and its rupees owed ahead.
   if (leftCut > 0) { spare.fine[r.metal] = (spare.fine[r.metal] ?? 0) + leftCut; spare.paise -= Math.round(leftCut * rate); }
   credit(r.date, r.amountPaise, r.metal, r.fineMg);
  }
 }
 const oldestOpenDays = open.length ? dayCount(open[0].date, on) : 0;
 const avgDays = took.length ? Math.round(took.reduce((s, d) => s + d, 0) / took.length) : null;
 const worst = Math.max(avgDays ?? 0, oldestOpenDays);
 const tone = avgDays === null && !open.length ? 'none' : worst <= creditDays.green ? 'green' : worst <= creditDays.black ? 'black' : 'red';
 return { avgDays, paid: took.length, open: open.length, oldestOpenDays, lastInvoiceDays: lastSale ? dayCount(lastSale, on) : null, tone };
}
// Annex Reminder (More apps, reminders.rs): a payment to remember — salary, a vendor or purchase bill, rent, a loan instalment, tax, a
// utility bill — due on a date, once or again every week, month, quarter or year, optionally for an employee or a customer/supplier. Marking
// it paid keeps the payment in its history and moves a repeating one to its next date; a one-time one closes. Reminders post nothing to a
// balance: the payment itself is still entered under Payments or Work payments. remindDays: how many days before it starts reminding.
// sourceKind and sourceId: a reminder an order (its due date) or a planner milestone keeps in step (types order, milestone); that record
// writes its name, date and person, and marking it done files no expense (a milestone's ticks the milestone).
// Since v1.84 a reminder need not be of money: taskReminderTypes (a task, a call, a meeting, a renewal, a birthday…) have no amount, are
// marked done instead of paid and file nothing under Expenses; they repeat, end and email as the others do.
export type ReminderType = 'salary'|'bill'|'purchase'|'rent'|'loan'|'tax'|'utility'|'other'|'order'|'milestone'|'work'|'task'|'call'|'follow'|'meeting'|'delivery'|'renewal'|'event';
// Repeat: the usual steps, or custom (every N days, weeks, months or years). until (a date) or times (payments) end a repeating one;
// count is how many times it was marked paid in all. mail: it emails mailTo (blank: Settings → Notifications) when it starts reminding,
// on its due day and once when overdue; mailedAt is the last email.
export type ReminderRepeat = 'once'|'daily'|'weekly'|'biweekly'|'monthly'|'bimonthly'|'quarterly'|'halfyearly'|'yearly'|'custom';
export type ReminderUnit = 'day'|'week'|'month'|'year';
// expenseId: the expense the payment was filed as under Expenses (none: it was kept out).
export interface ReminderPaid { dueDate: string; date: string; amountPaise: number; note?: string; by?: string; expenseId?: string }
// flow: money the company pays ('') or receives ('receive'); a receiving reminder's payment goes into Expenses & Incomes as an income.
export interface Reminder { id: string; title: string; type: ReminderType; flow?: ''|'receive'; amountPaise: number; dueDate: string; repeat: ReminderRepeat; every?: number; unit?: ReminderUnit; until?: string; times?: number; count: number; partyKind?: ''|'customers'|'employees'; partyId?: string; notes?: string; remindDays: number; mail: boolean; mailTo?: string[]; mailedAt?: string; done: boolean; paid?: ReminderPaid[]; sourceKind?: 'orders'|'planners'|'works'; sourceId?: string }
export type ReminderInput = Pick<Reminder,'title'|'type'|'flow'|'amountPaise'|'dueDate'|'repeat'|'every'|'unit'|'until'|'times'|'partyKind'|'partyId'|'notes'|'remindDays'|'mail'|'mailTo'> & { done?: boolean };
export const reminderTypes: Record<ReminderType,string> = { salary:'Salary', bill:'Vendor bill', purchase:'Purchase payment', rent:'Rent', loan:'Loan / EMI', tax:'Tax / GST', utility:'Electricity & utilities', other:'Other payment', order:'Order', milestone:'Milestone', work:'Work', task:'Task', call:'Phone call', follow:'Follow-up', meeting:'Meeting', delivery:'Delivery', renewal:'Renewal', event:'Birthday / event' };
export const reminderRepeats: Record<ReminderRepeat,string> = { once:'Once', daily:'Every day', weekly:'Every week', biweekly:'Every 2 weeks', monthly:'Every month', bimonthly:'Every 2 months', quarterly:'Every 3 months', halfyearly:'Every 6 months', yearly:'Every year', custom:'Custom…' };
export const reminderUnits: Record<ReminderUnit,[one: string, many: string]> = { day:['day','days'], week:['week','weeks'], month:['month','months'], year:['year','years'] };
// How often, in words: "Every month", "Every 10 days", "Every month · 12 times (5 paid)", "Every week · until 31 Mar 2027".
export const reminderRepeatLabel = (r: Pick<Reminder,'repeat'|'every'|'unit'|'until'|'times'|'count'|'paid'>) => {
 const every = r.repeat === 'custom' && r.every && r.unit ? (r.every === 1 ? `Every ${reminderUnits[r.unit][0]}` : `Every ${r.every} ${reminderUnits[r.unit][1]}`) : reminderRepeats[r.repeat] ?? r.repeat;
 if (r.repeat === 'once') return every;
 const paid = Math.max(r.count ?? 0, r.paid?.length ?? 0);
 return [every, r.times ? `${r.times} times (${paid} paid)` : '', r.until ? `until ${dateLabel(r.until)}` : ''].filter(Boolean).join(' · ');
};
// Whom a type is usually for: salaries an employee, bills a supplier (a customer record).
export const reminderParty: Record<ReminderType,''|'customers'|'employees'> = { salary:'employees', bill:'customers', purchase:'customers', rent:'', loan:'', tax:'', utility:'', other:'', order:'customers', milestone:'', work:'employees', task:'', call:'customers', follow:'customers', meeting:'customers', delivery:'customers', renewal:'', event:'' };
// The types a reminder of its own can have; order and milestone come only from an order or a planner.
export const ownReminderTypes = (['salary','bill','purchase','rent','loan','tax','utility','other'] as const);
// The types that are something to do, not a payment (reminders.rs, is_task).
export const taskReminderTypes = (['task','call','follow','meeting','delivery','renewal','event'] as const);
export const isTaskReminder = (t: ReminderType) => (taskReminderTypes as readonly ReminderType[]).includes(t);
// Where a reminder that follows a record opens it.
export const reminderSourceHref = (r: Pick<Reminder,'sourceKind'|'sourceId'>) => r.sourceKind === 'orders' ? `/orders/${r.sourceId}` : r.sourceKind === 'planners' ? `/planner?open=${(r.sourceId ?? '').split(':')[0]}` : r.sourceKind === 'works' ? `/works/${r.sourceId}` : '';

// Planner (More apps → Planner, planner.rs): a name, notes and milestones. A milestone with a due date that reminds keeps a reminder
// in Annex Reminder (type milestone), remindDays before; ticking the milestone closes it, and marking that reminder done ticks it.
export interface Milestone { id: string; title: string; dueDate?: string; remind: boolean; remindDays: number; done: boolean; doneOn?: string; notes?: string }
export interface Planner { id: string; name: string; notes?: string; milestones: Milestone[]; createdAt: string; updatedAt: string }
export type PlannerInput = Pick<Planner,'name'|'notes'> & { milestones: (Omit<Milestone,'id'|'doneOn'> & { id?: string })[] };
// Days from one date to another (negative: already past).
export const daysUntil = (date: string, from = today()) => Math.round((Date.parse(`${date}T00:00:00Z`) - Date.parse(`${from}T00:00:00Z`)) / 86400000);
// overdue (past its date), today, soon (within its remind days), later, or done (a one-time reminder paid). The first three are "due".
export type ReminderState = 'overdue'|'today'|'soon'|'later'|'done';
export const reminderState = (r: Reminder, from = today()): ReminderState => { if (r.done) return 'done'; const d = daysUntil(r.dueDate, from); return d < 0 ? 'overdue' : d === 0 ? 'today' : d <= r.remindDays ? 'soon' : 'later'; };
export const reminderDue = (r: Reminder) => ['overdue','today','soon'].includes(reminderState(r));
export const reminderWhen = (r: Reminder, from = today()) => { if (r.done) return 'Closed'; const d = daysUntil(r.dueDate, from); return d < 0 ? `${-d} day${d === -1 ? '' : 's'} overdue` : d === 0 ? 'Due today' : d === 1 ? 'Due tomorrow' : `Due in ${d} days`; };

// Informational product weight/size ranges: mirrors labels.rs matchWeightRangeForProduct.
export const rangeTypeOf = (p?: Pick<ERPRecord,'rangeType'>): RangeType => p?.rangeType === 'size_to_weights' ? 'size_to_weights' : 'weight_to_sizes';
export const weightFitsRange = (r: Pick<WeightRange,'minMg'|'maxMg'>, netMg: number) => netMg >= r.minMg && (r.maxMg === 0 || netMg <= r.maxMg);
export function matchWeightRange(p: Pick<ERPRecord,'rangeType'|'weightRanges'> | undefined, netMg: number, size = ''): WeightRange | undefined {
 const ranges = p?.weightRanges ?? [];
 if (!ranges.length || netMg <= 0) return undefined;
 const norm = size.trim().toLowerCase();
 if (rangeTypeOf(p) === 'size_to_weights') {
  if (norm) {
   return ranges.find(r => (r.size ?? '').trim().toLowerCase() === norm && weightFitsRange(r, netMg))
    ?? ranges.find(r => !(r.size ?? '').trim() && weightFitsRange(r, netMg));
  }
  const blank = ranges.find(r => !(r.size ?? '').trim() && weightFitsRange(r, netMg));
  if (blank) return blank;
  const hits = ranges.filter(r => weightFitsRange(r, netMg));
  return hits.length === 1 ? hits[0] : undefined;
 }
 if (norm) {
  const withSize = ranges.find(r => weightFitsRange(r, netMg) && (r.sizes ?? []).some(s => s.trim().toLowerCase() === norm));
  if (withSize) return withSize;
 }
 return ranges.find(r => weightFitsRange(r, netMg) && !(r.sizes?.length)) ?? ranges.find(r => weightFitsRange(r, netMg));
}
export function weightRangeText(wr: WeightRange, type: RangeType = 'weight_to_sizes'): string {
 const bounds = wr.minMg > 0 && wr.maxMg === wr.minMg ? grams(wr.minMg) : `${grams(wr.minMg)} – ${wr.maxMg ? grams(wr.maxMg) : '∞'}`;
 const head = wr.name ? `${wr.name} (${bounds})` : bounds;
 if (type === 'size_to_weights') return wr.size ? `${wr.size} · ${head}` : head;
 return wr.sizes?.length ? `${head} · ${wr.sizes.join(', ')}` : head;
}
// A contact the company added on its Contacts page (contacts.rs): someone who is none of its records. about: what they are (Courier).
export interface Contact { id: string; name: string; businessName?: string; about?: string; phones?: string[]; email?: string; address?: string; city?: string; state?: string; notes?: string; createdAt: string; updatedAt: string }
// Someone the Contacts page lists (contact_list.rs): a customer, an employee, a buyer on retail bills or a contact added there. who is where
// they are from and their ID there; about, a record's code, a buyer's bills, or what the contact is. on: the page lists them (an export).
export interface ContactRow { who: string; from: 'customers' | 'employees' | 'retail' | 'added'; id: string; name: string; businessName: string; about: string; phones: string[]; email: string; address: string; city: string; state: string; notes: string; tags: { id: string; name: string }[]; on?: boolean }
// The tags of the Contacts page (contact_tags.rs), people: how many have it; and which of them are on a person it lists.
export interface ContactTag { id: string; name: string; people?: number }
export interface TaggedContact { who: string; tagIds: string[]; updatedAt: string }
export type ContactInput = Pick<Contact,'name'|'businessName'|'about'|'phones'|'email'|'address'|'city'|'state'|'notes'>;
// What a phone's .vcf file brings: people added, people brought up to date, people with nothing new, and those left out.
export interface ContactImport { created: number; updated: number; same: number; skipped: number }
// What tidying the contacts changes: numbers written without +91 or 0, and contacts that become part of one with the same number.
export interface ContactTidy { numbers: number; contacts: number }
