import { BookOpen, Car, ChefHat, Footprints, Gem, Package, Pill, Shirt, ShoppingBasket, Smartphone, Sofa, Sparkles, Tv, UtensilsCrossed, Wrench } from '@lucide/svelte';
import type { Company, GSTSetup, Line, PriceSlab } from './types';
// A company's industry and its GST setup. Mirrors the API's industry.go: the same industries, slabs, HSN and SAC codes, rates and
// rules (clothing and footwear taxed by the value of a piece; restaurants and caterers 5% without input tax credit, 18% with).
// The rates are the common ones under GST 2.0 (from 22 September 2025); each product keeps its own slab.
export type IndustryKey = 'jewellery'|'clothing'|'footwear'|'catering'|'restaurant'|'grocery'|'electronics'|'mobile'|'pharmacy'|'cosmetics'|'hardware'|'furniture'|'stationery'|'automobile'|'other';
export interface GstRate { label: string; hsn: string; taxBps: number }
export interface Industry {
 key: IndustryKey; name: string; hint: string;
 // gold: works in gold or silver (jewellery); every other works in General, counted by count (g, kg or pcs) unless chosen.
 gold?: boolean; count: 'g'|'kg'|'pcs';
 // piece: what one of its goods is called where a count shows (pieces, pairs, plates).
 piece: string;
 taxBps: number; hsn: string; priceSlab?: PriceSlab; food?: boolean; rates: GstRate[];
 // making: it makes or works on goods, so Processes stay on the sidebar.
 making?: boolean;
}
const apparel: PriceSlab = { limitPaise: 250000, lowBps: 500, highBps: 1800 };
export const industries: Industry[] = [
 { key:'jewellery', name:'Jewellery', hint:'Gold and silver jewellery, bullion', gold:true, count:'g', piece:'pieces', taxBps:300, hsn:'7113', making:true,
  rates:[{label:'Gold and silver jewellery',hsn:'7113',taxBps:300},{label:'Gold bullion and coins',hsn:'7108',taxBps:300},{label:'Silver bars and articles',hsn:'7106',taxBps:300},{label:'Cut and polished diamonds',hsn:'7102',taxBps:25},{label:'Making charges (job work)',hsn:'998892',taxBps:500},{label:'Imitation jewellery',hsn:'7117',taxBps:300}] },
 { key:'clothing', name:'Clothing & textiles', hint:'Garments, sarees, fabric, tailoring', count:'pcs', piece:'pieces', taxBps:500, hsn:'6109', priceSlab:apparel, making:true,
  rates:[{label:'Knitted garments (T-shirts, hosiery)',hsn:'6109',taxBps:500},{label:'Woven garments (shirts, trousers)',hsn:'6205',taxBps:500},{label:'Sarees and dress material',hsn:'5407',taxBps:500},{label:'Cotton fabric',hsn:'5208',taxBps:500},{label:'Stitching and tailoring',hsn:'998821',taxBps:500}] },
 { key:'footwear', name:'Footwear', hint:'Shoes, sandals, slippers', count:'pcs', piece:'pairs', taxBps:500, hsn:'6403', priceSlab:apparel, making:true,
  rates:[{label:'Leather footwear',hsn:'6403',taxBps:500},{label:'Textile and sports footwear',hsn:'6404',taxBps:500},{label:'Rubber and plastic footwear',hsn:'6402',taxBps:500},{label:'Shoe care and accessories',hsn:'3405',taxBps:1800}] },
 { key:'catering', name:'Catering & events', hint:'Outdoor catering, menus by the plate', count:'pcs', piece:'plates', taxBps:500, hsn:'996337', food:true,
  rates:[{label:'Outdoor catering, without input tax credit',hsn:'996337',taxBps:500},{label:'Catering at specified premises, with input tax credit',hsn:'996337',taxBps:1800},{label:'Event and decoration services',hsn:'998596',taxBps:1800},{label:'Tent and furniture hire',hsn:'997319',taxBps:1800}] },
 { key:'restaurant', name:'Restaurant & café', hint:'Dine-in, takeaway, cloud kitchen', count:'pcs', piece:'plates', taxBps:500, hsn:'996331', food:true,
  rates:[{label:'Restaurant service, without input tax credit',hsn:'996331',taxBps:500},{label:'Restaurant in a hotel over ₹7,500 a room night',hsn:'996331',taxBps:1800},{label:'Packaged drinks and water',hsn:'2202',taxBps:1800}] },
 { key:'grocery', name:'Grocery & FMCG', hint:'Kirana, supermarket, distributor', count:'kg', piece:'packs', taxBps:500, hsn:'2106',
  rates:[{label:'Unbranded rice, flour, pulses',hsn:'1006',taxBps:0},{label:'Packaged food and snacks',hsn:'2106',taxBps:500},{label:'Soaps, shampoo, toothpaste',hsn:'3401',taxBps:500},{label:'Ghee, butter, cheese',hsn:'0405',taxBps:500},{label:'Aerated drinks',hsn:'2202',taxBps:4000}] },
 { key:'electronics', name:'Electronics & appliances', hint:'TVs, ACs, kitchen appliances', count:'pcs', piece:'pieces', taxBps:1800, hsn:'8516',
  rates:[{label:'Televisions',hsn:'8528',taxBps:1800},{label:'Air conditioners',hsn:'8415',taxBps:1800},{label:'Refrigerators and washing machines',hsn:'8418',taxBps:1800},{label:'Kitchen appliances',hsn:'8516',taxBps:1800},{label:'Repair service',hsn:'998713',taxBps:1800}] },
 { key:'mobile', name:'Mobiles & accessories', hint:'Phones, chargers, repairs', count:'pcs', piece:'pieces', taxBps:1800, hsn:'8517',
  rates:[{label:'Mobile phones',hsn:'8517',taxBps:1800},{label:'Chargers and adapters',hsn:'8504',taxBps:1800},{label:'Earphones and speakers',hsn:'8518',taxBps:1800},{label:'Cases and screen guards',hsn:'3926',taxBps:1800},{label:'Mobile repair',hsn:'998713',taxBps:1800}] },
 { key:'pharmacy', name:'Pharmacy & medical', hint:'Medicines, devices, wellness', count:'pcs', piece:'packs', taxBps:500, hsn:'3004',
  rates:[{label:'Medicines',hsn:'3004',taxBps:500},{label:'Medical devices and diagnostics',hsn:'9018',taxBps:500},{label:'Bandages and dressings',hsn:'3005',taxBps:500},{label:'Health supplements',hsn:'2106',taxBps:500}] },
 { key:'cosmetics', name:'Beauty & cosmetics', hint:'Make-up, skin and hair care, salons', count:'pcs', piece:'pieces', taxBps:1800, hsn:'3304',
  rates:[{label:'Make-up and skin care',hsn:'3304',taxBps:1800},{label:'Hair oil and shampoo',hsn:'3305',taxBps:500},{label:'Perfumes',hsn:'3303',taxBps:1800},{label:'Soaps',hsn:'3401',taxBps:500},{label:'Salon services',hsn:'999721',taxBps:500}] },
 { key:'hardware', name:'Hardware & building material', hint:'Tools, paints, plumbing, cement', count:'pcs', piece:'pieces', taxBps:1800, hsn:'8205', making:true,
  rates:[{label:'Hand tools',hsn:'8205',taxBps:1800},{label:'Screws, nuts and bolts',hsn:'7318',taxBps:1800},{label:'Paints and varnishes',hsn:'3208',taxBps:1800},{label:'Cement',hsn:'2523',taxBps:1800},{label:'Pipes and fittings',hsn:'3917',taxBps:1800}] },
 { key:'furniture', name:'Furniture & home', hint:'Furniture, mattresses, decor', count:'pcs', piece:'pieces', taxBps:1800, hsn:'9403', making:true,
  rates:[{label:'Furniture',hsn:'9403',taxBps:1800},{label:'Seats and sofas',hsn:'9401',taxBps:1800},{label:'Mattresses',hsn:'9404',taxBps:1800},{label:'Home decor',hsn:'6913',taxBps:500}] },
 { key:'stationery', name:'Books & stationery', hint:'Books, notebooks, office supplies', count:'pcs', piece:'pieces', taxBps:1800, hsn:'9608',
  rates:[{label:'Printed books',hsn:'4901',taxBps:0},{label:'Exercise books and notebooks',hsn:'4820',taxBps:0},{label:'Pens',hsn:'9608',taxBps:1800},{label:'Office paper',hsn:'4802',taxBps:1800},{label:'Art and craft',hsn:'9609',taxBps:500}] },
 { key:'automobile', name:'Auto parts & service', hint:'Spares, lubricants, tyres, garage', count:'pcs', piece:'pieces', taxBps:1800, hsn:'8708', making:true,
  rates:[{label:'Motor vehicle parts',hsn:'8708',taxBps:1800},{label:'Lubricants',hsn:'2710',taxBps:1800},{label:'Tyres',hsn:'4011',taxBps:1800},{label:'Batteries',hsn:'8507',taxBps:1800},{label:'Vehicle service and repair',hsn:'998714',taxBps:1800}] },
 { key:'other', name:'Other goods', hint:'Any goods, by weight or piece', count:'g', piece:'pieces', taxBps:1800, hsn:'', making:true, rates:[] },
];
export const industryByKey = (key?: string) => industries.find(i => i.key === key);
// Mirrors the API's industryOf: its own, else what it works in says (gold or silver: jewellery; else other).
export const industryOf = (c: Pick<Company,'industry'|'worksIn'>): Industry => industryByKey(c.industry) ?? (c.worksIn === 'gold' || c.worksIn === 'silver' ? industries[0] : industryByKey('other')!);
// The GST setup a company of the industry starts with: registered, its slab and HSN, its slab by price.
export const startGST = (ind: Industry, scheme: GSTSetup['scheme'] = ''): GSTSetup => ({ scheme, taxBps: ind.taxBps, hsn: ind.hsn, ...(ind.priceSlab ? { priceSlab: { ...ind.priceSlab } } : {}) });
// Mirrors gstOf: the company's own setup, else its industry's.
export const gstOf = (c: Company): GSTSetup => c.settings?.gst ?? startGST(industryOf(c));
// Mirrors taxFree: under the composition scheme or not registered, the business charges no GST on what it sells.
export const taxFree = (g: GSTSetup) => g.scheme === 'composition' || g.scheme === 'none';
export const schemeLabels: Record<GSTSetup['scheme'], string> = { '': 'Regular (registered)', composition: 'Composition scheme', none: 'Not registered' };
// Mirrors slabFor: a product taxed by price takes the low or high slab by what one piece comes to before tax.
export function lineSlab(g: GSTSetup, l: Pick<Line,'taxBps'|'pieces'|'rateType'|'productId'>, byPrice: boolean, taxable: number) {
 const s = g.priceSlab;
 if (!byPrice || !s || !l.productId || l.rateType === 'qty') return l.taxBps;
 const each = l.pieces > 1 ? Math.trunc(taxable / l.pieces) : taxable;
 return each > s.limitPaise ? s.highBps : s.lowBps;
}
export const slabLabel = (s: PriceSlab) => `${s.lowBps / 100}% up to ₹${(s.limitPaise / 100).toLocaleString('en-IN')} a piece, ${s.highBps / 100}% above`;
// Each industry's icon, on the pickers and on Products in the sidebar.
export const industryIcons: Record<IndustryKey, typeof Gem> = { jewellery:Gem, clothing:Shirt, footwear:Footprints, catering:ChefHat, restaurant:UtensilsCrossed, grocery:ShoppingBasket, electronics:Tv, mobile:Smartphone, pharmacy:Pill, cosmetics:Sparkles, hardware:Wrench, furniture:Sofa, stationery:BookOpen, automobile:Car, other:Package };
// The GST 2.0 slabs a product or the usual slab picks from.
export const gstSlabs = [0, 25, 300, 500, 1800, 4000];
