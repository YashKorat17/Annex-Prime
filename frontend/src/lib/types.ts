export type Kind = 'customers' | 'products' | 'racks' | 'invoices' | 'estimates' | 'payments' | 'orders' | 'expenses' | 'commodities';
export type Page = 'overview' | Kind | 'files' | 'backups' | 'team' | 'activity' | 'settings';
// Weights are integer milligrams, money integer paise; touch, wastage and tax are hundredths of a percent (9160 = 91.6%).
// A line's bag rows are a number of bags of one bag weight; bag count and bag weight are their totals.
// Net weight = weight − bag weight. Rate is labour per kg of net weight, or per piece when rateType is 'piece'.
// A line's optional rack: issuing takes the net weight off it (stock out) or stores it there (stock in).
// With Tax bills (rateType 'qty'): amount = net × rate per gram, with the line's own HSN and GST. Retail (rateType 'retail'):
// rate of the quantity per gram = fine rate × (touch + wastage), and amount = net × that rate + net × labour per gram (ratePaise). Neither carries fine.
export interface Bag { count: number; bagWeightMg: number }
// stockTouchBps: the touch the stock moves at when it differs from the billed touch: bought at 50, stored at 50.50; sold at 51, taken from 50.50.
// discountPaise: the line's share of the bill's discount; tax falls on what is left.
export interface Line { productId: string; description: string; hsn: string; metal: string; touchBps: number; weightMg: number; bags: Bag[]; bagCount: number; bagWeightMg: number; netWeightMg: number; wastageBps: number; fineMg: number; rateType: 'weight'|'piece'|'qty'|'retail'; pieces: number; ratePaise: number; taxBps: number; amountPaise: number; taxPaise: number; rackId: string; rackName: string; stockTouchBps?: number; fineRatePaise?: number; discountPaise?: number }
export interface Comment { id: string; text: string; by: string; at: string }
// addedAt: when weight last came in; bills suggest the latest touch first.
export interface Stock { touchBps: number; weightMg: number; addedAt?: string }
// A product's own touch range with a minimum weight; every stock line in the range counts.
export interface StockGroup { id: string; name: string; minTouchBps: number; maxTouchBps: number; minStockMg: number }
export interface RackItem extends Stock { productId: string; productName: string; usedAt?: string }
// One edit for many products: fields left out stay as they are. A stock group replaces the product's group of the same name, or is added.
// group is the product or rack group; blank takes them out of their group. Racks take only this.
export type BulkEdit = { ids: string[]; stockGroups: Omit<StockGroup,'id'>[]; category?: string; group?: string; hsn?: string; taxBps?: number; saleRatePaise?: number; purchaseRatePaise?: number; saleWastageBps?: number; purchaseWastageBps?: number; minStockMg?: number };
export interface ERPRecord {
 id: string; kind: Kind; code: string; name: string; businessName: string; email: string; phones: string[]; address: string; city: string; state: string; gstin: string;
 openingFineGoldMg: number; openingFineSilverMg: number; openingPaise: number; creditLimitPaise: number; debitLimitPaise: number;
 closingPaise: number; closingFineGoldMg: number; closingFineSilverMg: number;
 // group: a product's group such as Chain, or a rack's group; those sharing the name form it. "Shop / Front Counter" is a group inside a group.
 category: string; group: string; metal: string; purity: string; hsn: string; qrCode: string; images: string[];
 saleRatePaise: number; purchaseRatePaise: number; saleWastageBps: number; purchaseWastageBps: number; minStockMg: number; stocks: Stock[]; stockGroups: StockGroup[]; rackItems: RackItem[];
 // A metal stock check (direction 'check') holds what was weighed in weightMg and the computer's stock that day in bookMg.
 minTouchBps: number; maxTouchBps: number; weightMg: number; bookMg: number; ratePaise: number; amountPaise: number; paidPaise: number; taxBps: number;
 customerId: string; customerName: string; invoiceId: string; paymentId: string; convertedId: string; method: string; status: string;
 // noTax: a without-tax invoice; igst: the party was in another state when the bill was saved. A payment's parts are rows of cash, fine and
 // fine cut; amountPaise (cash, its methods in method), fineMg and cutFineMg / cutPaise hold their totals, and ratePaise the fine cut rate when every row shares it.
 // discountPaise: a retail invoice's discount, off before tax. cash and returnPaise: a payment's cash counter, the notes taken and the change given back.
 type: string; noTax: boolean; igst: boolean; discountPaise: number; direction: string; parts: PayPart[]; cash?: NoteCount[]; returnPaise?: number; fineMg: number; cutFineMg: number; cutPaise: number; comments: Comment[];
 date: string; dueDate: string; notes: string; lines: Line[]; createdAt: string; updatedAt: string; is_delete?: boolean;
 // Issued invoices and payments: the party's balance (₹, and fine in the record's metal) just before and after posting.
 balance?: { beforePaise: number; beforeFineMg: number; afterPaise: number; afterFineMg: number };
 // Sent with an edit, never returned. Product form: stock changes as signed weights per touch, with their reason.
 // Rack form: keepStock leaves product stock alone; baseAt is the updatedAt the form opened with.
 stockMoves?: Stock[]; stockReason?: string; keepStock?: boolean; baseAt?: string;
}
// One row of a payment: cash (amount and method), fine metal, or a fine cut that settles fine at a rate per gram (amount = fine × rate).
export interface PayPart { mode: 'cash'|'fine'|'cut'; amountPaise: number; method: string; fineMg: number; ratePaise: number }
export const payMethods = ['Cash','Bank transfer','UPI','Card','Cheque'];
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
export interface User { id: string; name: string; email: string; username?: string; role: string; active: boolean; createdAt: string }
// Business details from registration; goldMg and silverMg are the metal stock balances.
export interface Company { id: string; name: string; slug: string; currency: string; businessType?: string; email?: string; phone?: string; address?: string; city?: string; state?: string; pincode?: string; gstin?: string; pan?: string; goldMg?: number; silverMg?: number; print?: PrintSettings; settings?: Settings }
// How the company works: the metal the app opens in (oneMetal: the only one, with no Gold | Silver switch),
// decimals for weights, low-stock emails (mailTo empty: the business email), and rack auto-remove: lines of
// rackClearMg or less, unused for rackClearAfter months or days, come off their rack. Mirrors the API's settingsOf.
export interface Settings { metal: Metal; oneMetal: boolean; weightDecimals: number; lowStockMail: boolean; mailTo: string[]; rackClear: boolean; rackClearMg: number; rackClearAfter: number; rackClearUnit: 'months'|'days' }
export const settingsOf = (c: Company): Settings => ({ metal:'Gold', oneMetal:false, weightDecimals:3, lowStockMail:true, rackClear:false, rackClearMg:0, ...c.settings, mailTo: c.settings?.mailTo ?? [], rackClearAfter: c.settings?.rackClearAfter || 6, rackClearUnit: c.settings?.rackClearUnit || 'months' });
// How documents print, shared by the company: page size, copies on one sheet, which copies, which details, the signature.
export interface PrintSettings { pageSize: 'A4'|'A5'|'Letter'|'Legal'; perPage: 1|2; copies: string[]; show: string[]; signImage: string; signLabel: string }
export const pageSizes = ['A4','A5','Letter','Legal'] as const;
export const copyNames = ['Original','Duplicate','Triplicate'];
// The details a printout can show; the same list the API accepts.
export const printParts: [group: string, parts: [key: string, label: string][]][] = [
 ['Business', [['businessType','Business type'],['companyAddress','Address, city, state, PIN'],['companyPhone','Phone'],['companyEmail','Email'],['companyGstin','GSTIN'],['companyPan','PAN']]],
 ['Customer or supplier', [['partyBusiness','Business name'],['partyAddress','Address'],['partyPhone','Phone numbers'],['partyEmail','Email'],['partyGstin','GSTIN']]],
 ['Document', [['hsn','HSN codes'],['bags','Bag details'],['balance','Balance before and after'],['notes','Notes'],['comments','Comments'],['signature','Authorised signature']]],
];
export const defaultPrint = (): PrintSettings => ({ pageSize:'A4', perPage:1, copies:['Original'], show: printParts.flatMap(([, parts]) => parts.map(([key]) => key)), signImage:'', signLabel:'Authorised Signatory' });
// Documents print as their PDF; customers, products and racks print their own page or label.
export const printsPDF = (r: ERPRecord) => ['invoices','estimates','orders','payments','expenses','commodities'].includes(r.kind);
export const printOf = (c: Company): PrintSettings => { const d = defaultPrint(); return { ...d, ...c.print, show: c.print?.show ?? d.show, copies: c.print?.copies?.length ? c.print.copies : d.copies }; };
export interface FileMeta { id: string; name: string; type: string; size: number; createdAt: string; createdBy: string; createdByName: string }
export interface Backup { id: string; status: 'running'|'ready'|'failed'; auto: boolean; size: number; counts: Record<string,number>; error?: string; createdAt: string; createdByName: string }
export interface Audit { id: string; actor: string; actorId?: string; actorEmail?: string; actorRole?: string; entity?: string; action: string; recordId: string; detail: string; at: string; requestId?: string; ip?: string; userAgent?: string; before?: Record<string,unknown>; after?: Record<string,unknown>; changes?: { field: string; before: unknown; after: unknown }[] }
export interface Workspace { records: ERPRecord[]; team: User[]; audit: Audit[] }
export const businessTypes = ['Retailer','Wholesaler','Manufacturer','Refiner','Trader','Other'];
export const indianStates = ['Andhra Pradesh','Arunachal Pradesh','Assam','Bihar','Chhattisgarh','Goa','Gujarat','Haryana','Himachal Pradesh','Jharkhand','Karnataka','Kerala','Madhya Pradesh','Maharashtra','Manipur','Meghalaya','Mizoram','Nagaland','Odisha','Punjab','Rajasthan','Sikkim','Tamil Nadu','Telangana','Tripura','Uttar Pradesh','Uttarakhand','West Bengal','Andaman And Nicobar Islands','Chandigarh','Dadra And Nagar Haveli And Daman And Diu','Delhi','Jammu And Kashmir','Ladakh','Lakshadweep','Puducherry'];
export const kinds: Kind[] = ['customers','products','racks','invoices','estimates','payments','orders','expenses','commodities'];
export const money = (paise: number) => new Intl.NumberFormat('en-IN', { style: 'currency', currency: 'INR', minimumFractionDigits: 2, maximumFractionDigits: 2 }).format(paise / 100);
// Weights show the company's decimals (Settings.weightDecimals), set by setWeightDecimals when the company loads.
let weightDecimals = 3;
export const setWeightDecimals = (n: number) => { weightDecimals = n; };
export const weightNumber = (mg: number) => (mg / 1000).toLocaleString('en-IN', { minimumFractionDigits: weightDecimals, maximumFractionDigits: weightDecimals });
export const grams = (mg: number) => `${weightNumber(mg)} g`;
// A stock check's difference (weighed − computer): +2.000 g means more metal than the computer shows.
export const signedGrams = (mg: number) => `${mg > 0 ? '+' : mg < 0 ? '-' : ''}${grams(Math.abs(mg))}`;
export const percent = (bps: number) => `${(bps / 100).toLocaleString('en-IN', { maximumFractionDigits: 2 })}%`;
export const today = () => new Intl.DateTimeFormat('en-CA', {timeZone:'Asia/Kolkata', year:'numeric', month:'2-digit', day:'2-digit'}).format(new Date());
export const dateLabel = (date: string) => date ? new Intl.DateTimeFormat('en-IN', {day:'2-digit',month:'short',year:'numeric'}).format(new Date(date.slice(0,10)+'T12:00:00')) : '—';
// crypto.randomUUID only exists on HTTPS or localhost; phones on the LAN use plain HTTP.
export const uid = () => typeof crypto.randomUUID === 'function' ? crypto.randomUUID() : '10000000-1000-4000-8000-100000000000'.replace(/[018]/g, c => (Number(c) ^ crypto.getRandomValues(new Uint8Array(1))[0] & 15 >> Number(c) / 4).toString(16));
export const imageSrc = (image: string) => image.startsWith('data:') ? image : `/api/images/${image}`;
export const blankRecord = (kind: Kind): ERPRecord => ({ id:'',kind,code:'',name:'',businessName:'',email:'',phones:[],address:'',city:'',state:'',gstin:'',openingFineGoldMg:0,openingFineSilverMg:0,openingPaise:0,creditLimitPaise:0,debitLimitPaise:0,closingPaise:0,closingFineGoldMg:0,closingFineSilverMg:0,category:'',group:'',metal:'',purity:'',hsn:'',qrCode:'',images:[],saleRatePaise:0,purchaseRatePaise:0,saleWastageBps:0,purchaseWastageBps:0,minStockMg:0,stocks:[],stockGroups:[],rackItems:[],minTouchBps:0,maxTouchBps:0,weightMg:0,bookMg:0,ratePaise:0,amountPaise:0,paidPaise:0,taxBps:300,customerId:'',customerName:'',invoiceId:'',paymentId:'',convertedId:'',type:kind==='invoices'||kind==='estimates'?'sales':'',noTax:false,igst:false,discountPaise:0,direction:kind==='payments'?'received':kind==='commodities'?'in':'',parts:[],fineMg:0,cutFineMg:0,cutPaise:0,comments:[],method:'Bank transfer',status:'active',date:today(),dueDate:'',notes:'',lines:[],createdAt:'',updatedAt:'' });
// API rows omit arrays the record never had; give every row the full shape.
export const normalize = (r: ERPRecord): ERPRecord => ({ ...blankRecord(r.kind), ...r, phones: r.phones ?? [], images: r.images ?? [], stocks: r.stocks ?? [], stockGroups: r.stockGroups ?? [], rackItems: r.rackItems ?? [], lines: (r.lines ?? []).map(l => ({ ...l, bags: l.bags ?? [], netWeightMg: l.netWeightMg || l.weightMg, rateType: l.rateType || 'weight', rackId: l.rackId ?? '', rackName: l.rackName ?? '' })), comments: r.comments ?? [], type: r.type || blankRecord(r.kind).type, parts: r.parts?.length ? r.parts : legacyParts(r) });
// Payments saved before rows held one total of each.
const legacyParts = (r: ERPRecord): PayPart[] => r.kind !== 'payments' ? [] : [
 ...(r.amountPaise ? [{ mode:'cash' as const, amountPaise:r.amountPaise, method:r.method||'Cash', fineMg:0, ratePaise:0 }] : []),
 ...(r.fineMg ? [{ mode:'fine' as const, amountPaise:0, method:'', fineMg:r.fineMg, ratePaise:0 }] : []),
 ...(r.cutFineMg ? [{ mode:'cut' as const, amountPaise:r.cutPaise, method:'', fineMg:r.cutFineMg, ratePaise:r.ratePaise }] : []),
];
export const statusLabels: Record<string,string> = {paid:'Paid',partial:'Part paid',issued:'Unpaid',draft:'Draft',active:'Active',open:'Open',in_progress:'In progress',ready:'Ready',completed:'Completed',recorded:'Recorded',converted:'Converted',cancelled:'Cancelled',low:'Low stock',ok:'In stock',inactive:'Inactive',over:'Over limit',running:'Running',failed:'Failed',in:'Added',out:'Removed',check:'Stock check'};
export const canWrite = (role: string, kind: string) => role === 'owner' || role === 'admin' || (role === 'manager' && kind !== 'team') || (role === 'accountant' && ['customers','invoices','estimates','payments','expenses','files'].includes(kind)) || (role === 'staff' && ['customers','estimates','orders','files'].includes(kind));
export const stockTotal = (p: ERPRecord) => p.stocks.reduce((sum, s) => sum + s.weightMg, 0);
// A product's stock group holds every stock line of that product with a touch in its range, including stock added later.
export const groupStock = (p: ERPRecord, g: StockGroup) => p.stocks.filter(s => s.touchBps >= g.minTouchBps && s.touchBps <= g.maxTouchBps).reduce((sum, s) => sum + s.weightMg, 0);
// Rack lines by their product's stock groups, counted as groupStock counts them; lines outside every group come last, as group null.
export function byStockGroup<T extends { productId: string }>(lines: T[], touchBps: (line: T) => number, records: ERPRecord[]) {
 const out: { productId: string; group: StockGroup | null; lines: T[] }[] = [];
 for (const productId of new Set(lines.map(x => x.productId))) {
  const own = lines.filter(x => x.productId === productId), groups = records.find(p => p.id === productId)?.stockGroups ?? [];
  const inRange = (g: StockGroup, x: T) => touchBps(x) >= g.minTouchBps && touchBps(x) <= g.maxTouchBps;
  for (const group of groups) { const held = own.filter(x => inRange(group, x)); if (held.length) out.push({ productId, group, lines: held }); }
  const loose = own.filter(x => !groups.some(g => inRange(g, x)));
  if (loose.length) out.push({ productId, group: null, lines: loose });
 }
 return out;
}
// Rows under their group's name, A to Z, with the ungrouped (name '') last.
export function byGroup<T>(rows: T[], groupOf: (row: T) => string) {
 const names = [...new Set(rows.map(groupOf))].sort((a, b) => Number(!a) - Number(!b) || a.localeCompare(b));
 return names.map(name => ({ name, rows: rows.filter(x => groupOf(x) === name) }));
}
// A group inside a group is one path, "Shop / Front Counter": its levels, every path a set of groups holds, and its parent.
export const groupLevels = (path: string) => path.split('/').map(x => x.trim()).filter(Boolean);
export const groupJoin = (levels: string[]) => levels.join(' / ');
export const groupParent = (path: string) => groupJoin(groupLevels(path).slice(0, -1));
export const groupPaths = (groups: string[]) => [...new Set(groups.flatMap(g => groupLevels(g).map((_, i, all) => groupJoin(all.slice(0, i + 1)))))].sort();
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
export const lowGroups = (p: ERPRecord) => p.stockGroups.filter(g => g.minStockMg > 0 && groupStock(p, g) <= g.minStockMg);
export const isLow = (p: ERPRecord) => p.kind === 'products' && ((p.minStockMg > 0 && stockTotal(p) <= p.minStockMg) || lowGroups(p).length > 0);
// One row per product at or below its overall minimum and per product stock group at or below its own.
export const lowStock = (products: ERPRecord[]) => products.flatMap(p => [...(p.minStockMg > 0 && stockTotal(p) <= p.minStockMg ? [{ key: p.id, product: p, label: p.code, held: stockTotal(p), min: p.minStockMg }] : []), ...lowGroups(p).map(g => ({ key: p.id + g.id, product: p, label: `Stock group ${g.name}`, held: groupStock(p, g), min: g.minStockMg }))]);
export const invoiceTypes: Record<string,string> = { sales:'Sales', retail:'Retail', purchase:'Purchase', sales_return:'Sales return', purchase_return:'Purchase return' };
// +1: the party owes us more and stock goes out; −1: the reverse. Matches the API's invoiceSign.
export const invoiceSign: Record<string,number> = { sales:1, retail:1, purchase:-1, sales_return:-1, purchase_return:1 };
export const taxLabel = (r: ERPRecord) => r.noTax ? 'Without tax' : 'With tax';
// How a bill's lines read: a retail bill, a With Tax bill (name, HSN, qty, rate, GST, amount), or the full weight, touch and bag lines.
export const lineStyle = (r: Pick<ERPRecord,'type'|'lines'>) => r.type === 'retail' ? 'retail' : r.lines.length && r.lines.every(l => l.rateType === 'qty') ? 'tax' : 'full';
// A payment's rows: cash, fine metal, and fine cuts that turn fine into an amount.
export const payModes: Record<PayPart['mode'],string> = { cash:'Cash', fine:'Fine', cut:'Fine cut' };
export const partLabel = (p: PayPart, metal: string) => p.mode === 'cash' ? `${money(p.amountPaise)} · ${p.method}` : p.mode === 'fine' ? `${metal} ${grams(p.fineMg)}` : `${grams(p.fineMg)} × ${money(p.ratePaise)}/g = ${money(p.amountPaise)}`;
export const partsOf = (r: ERPRecord) => r.parts?.length ? r.parts : legacyParts(r);
// What was paid against a bill, by method, and the change handed back at the counter.
export function billPaid(invoice: ERPRecord, records: ERPRecord[]) {
 const payments = records.filter(x => x.kind === 'payments' && x.invoiceId === invoice.id), methods = new Map<string, number>();
 for (const p of payments.flatMap(partsOf)) if (p.mode === 'cash') methods.set(p.method, (methods.get(p.method) ?? 0) + p.amountPaise);
 return { methods: [...methods], returned: payments.reduce((s, p) => s + (p.returnPaise ?? 0), 0) };
}
export const paymentParts = (r: ERPRecord) => partsOf(r).map(p => ({ label: p.mode === 'cash' ? p.method : payModes[p.mode], value: partLabel(p, r.metal), short: p.mode === 'cash' ? money(p.amountPaise) : p.mode === 'fine' ? `${grams(p.fineMg)} fine` : `${money(p.amountPaise)} cut` }));
// The app works in one metal at a time (the header switch); these kinds belong to one, the rest (customers, racks, expenses) to both.
export type Metal = 'Gold' | 'Silver';
export const metals: Metal[] = ['Gold', 'Silver'];
export const metalKinds: Kind[] = ['products','invoices','estimates','orders','payments','commodities'];
export const inMetal = (r: ERPRecord, metal: Metal) => !metalKinds.includes(r.kind) || r.metal === metal;
// A customer's opening or closing fine in one metal.
export const fineOf = (c: ERPRecord, metal: string, opening = false) => metal === 'Silver' ? (opening ? c.openingFineSilverMg : c.closingFineSilverMg) : (opening ? c.openingFineGoldMg : c.closingFineGoldMg);
export type LineInput = Pick<Line, 'touchBps'|'weightMg'|'bags'|'wastageBps'|'rateType'|'pieces'|'ratePaise'|'stockTouchBps'|'fineRatePaise'> & { rackId?: string; rackName?: string; hsn?: string; taxBps?: number };
// Retail: what one gram costs before labour, and a line's labour. Mirrors the API's retailRate.
export const retailRate = (l: Pick<Line,'fineRatePaise'|'touchBps'|'wastageBps'>) => Math.round((l.fineRatePaise ?? 0) * (l.touchBps + l.wastageBps) / 10000);
export const retailLabour = (l: Pick<Line,'netWeightMg'|'ratePaise'>) => Math.round(l.netWeightMg * l.ratePaise / 1000);
// Mirrors the API's sumBags and priceLine: bag weight = Σ bags × bag weight, deducted from the weight;
// net = weight − bag weight; fine = net × (touch + wastage);
// amount = net × labour rate per kg, or pieces × rate per piece; With Tax and retail lines as Line says; tax from the product's slab.
export function priceLine(p: ERPRecord, input: LineInput): Line {
 const bags = input.bags ?? [];
 const weightMg = input.weightMg;
 const bagCount = bags.reduce((s, b) => s + b.count, 0);
 const bagWeightMg = bags.reduce((s, b) => s + b.count * b.bagWeightMg, 0);
 const netWeightMg = weightMg - bagWeightMg;
 const rupees = input.rateType === 'qty' || input.rateType === 'retail';
 const fineMg = rupees ? 0 : Math.round(netWeightMg * (input.touchBps + input.wastageBps) / 10000);
 const amountPaise = input.rateType === 'retail' ? Math.round(netWeightMg * retailRate(input) / 1000) + retailLabour({ netWeightMg, ratePaise: input.ratePaise })
  : input.rateType === 'qty' ? Math.round(netWeightMg * input.ratePaise / 1000)
  : input.rateType === 'piece' ? input.pieces * input.ratePaise : Math.round(netWeightMg * input.ratePaise / 1000000);
 const [hsn, taxBps] = input.rateType === 'qty' ? [input.hsn ?? p.hsn, input.taxBps ?? p.taxBps] : [p.hsn, p.taxBps];
 return { ...input, rackId: input.rackId ?? '', rackName: input.rackName ?? '', bags, weightMg, bagCount, bagWeightMg, productId: p.id, description: p.name, hsn, metal: p.metal, netWeightMg, fineMg, taxBps, amountPaise, taxPaise: Math.round(amountPaise * taxBps / 10000) };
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
export const bagsLabel = (l: Line) => l.bagCount ? `${l.bagCount} bag${l.bagCount > 1 ? 's' : ''} · ${grams(l.bagWeightMg)}` : '—';
export const bagRowsLabel = (l: Line) => l.bags.map(b => `${b.count} × ${grams(b.bagWeightMg)}`).join(' + ');
// Balances are positive when the party owes us: receivable; negative when we owe them: payable.
export const owed = (v: number, format: (n: number) => string) => v > 0 ? `${format(v)} receivable` : v < 0 ? `${format(-v)} payable` : 'Nil';
// Fine totals per metal, for invoice totals and balances.
export const fineTotals = (lines: Line[]) => lines.reduce((t, l) => (l.metal === 'Silver' ? t.silver += l.fineMg : t.gold += l.fineMg, t), { gold: 0, silver: 0 });
// A bill's fine in its own metal.
export const docFine = (r: ERPRecord) => { const f = fineTotals(r.lines); return r.metal === 'Silver' ? f.silver : f.gold; };
// Every record can be edited and deleted; the API reverses what a posted one (an issued invoice, a payment)
// changed and posts the corrected one. These say why not, or '' when it can.
export const editLock = (r: ERPRecord) => r.kind === 'invoices' && r.paidPaise > 0 ? 'Payments are set against this invoice: edit or delete those payments first' : '';
// Mirrors the API's canSoftDelete; customers and products used by documents are kept too (the API says so).
export const deleteLock = (r: ERPRecord) => editLock(r) || (r.kind === 'commodities' && r.paymentId ? 'Made by a fine payment: edit or delete that payment instead' : '');
export const canEdit = (r: ERPRecord) => !editLock(r);
export const canDelete = (r: ERPRecord) => !deleteLock(r);
// Issued invoices and payments changed stock and balances, which editing or deleting reverses.
export const isPosted = (r: ERPRecord) => (r.kind === 'invoices' && r.status !== 'draft') || r.kind === 'payments';
export const kindLabels: Record<Kind,{one:string;many:string}> = { customers:{one:'Customer',many:'Customers'}, products:{one:'Product',many:'Products'}, racks:{one:'Rack',many:'Racks'}, invoices:{one:'Invoice',many:'Invoices'}, estimates:{one:'Estimate',many:'Estimates'}, payments:{one:'Payment',many:'Payments'}, orders:{one:'Order',many:'Orders'}, expenses:{one:'Expense',many:'Expenses'}, commodities:{one:'Metal stock entry',many:'Metal stock'} };
// URL path of each module; metal stock reads better than its stored kind.
export const kindPath = (k: Kind) => k === 'commodities' ? 'metal-stock' : k;
export const pathKind = (p: string): Kind | undefined => p === 'metal-stock' ? 'commodities' : (kinds as string[]).includes(p) && p !== 'commodities' ? p as Kind : undefined;
// A label's paper and the clear margin kept inside its edges, in millimetres.
export interface LabelSize { w: number; h: number; m: number }
// A rack label this big also lists what is on the rack; smaller ones hold only the QR code and the name.
export const fullRackLabel = (s: LabelSize) => s.w >= 90 && s.h >= 130;
export const bytes = (n: number) => n < 1024 ? `${n} B` : n < 1048576 ? `${(n/1024).toFixed(1)} KB` : n < 1073741824 ? `${(n/1048576).toFixed(1)} MB` : `${(n/1073741824).toFixed(2)} GB`;
