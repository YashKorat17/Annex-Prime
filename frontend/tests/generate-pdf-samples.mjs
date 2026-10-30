import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { buildRecordPDF, buildCustomerStatementPDF, buildRackSheetsPDF, buildMetalStatementPDF } from '../src/lib/pdf.ts';
import { priceLine } from '../src/lib/types.ts';

const output = resolve('../.local/pdf-qa');
await mkdir(output, { recursive: true });
const fonts = {
  regular: (await readFile('public/fonts/Inter-Regular.ttf')).toString('base64'),
  semibold: (await readFile('public/fonts/Inter-SemiBold.ttf')).toString('base64'),
};
const company = { id: 'qa-company', name: 'Annex Jewellery & Precious Metals', slug: 'annex-jewellery', currency: 'INR' };
const make = (kind, id, extra = {}) => ({ id, kind, code: id, name: '', businessName: '', email: '', phones: [], address: '', gstin: '', category: '', metal: '', purity: '', hsn: '', qrCode: '', images: [], stocks: [], weightMg: 0, ratePaise: 0, saleRatePaise: 0, purchaseRatePaise: 0, saleWastageBps: 0, purchaseWastageBps: 0, minStockMg: 0, openingPaise: 0, amountPaise: 0, paidPaise: 0, taxBps: 300, customerId: 'customer', customerName: 'Ananya Sharma', invoiceId: '', convertedId: '', method: '', status: 'issued', date: '2026-10-26', dueDate: '', notes: '', lines: [], createdAt: '2026-10-26T12:00:00Z', updatedAt: '', ...extra });
const customer = make('customers', 'customer', { code: 'CUS-0001', name: 'Ananya Sharma', email: 'ananya@example.com', businessName: 'Sharma Jewellers', phones: ['+91 90000 00000'], address: 'Sample showroom address, Jaipur, Rajasthan 302001', status: 'active' });
const lines = Array.from({length: 32}, (_, i) => priceLine({ id: `p-${i}`, name: `Handcrafted ${i%2?'silver anklet':'gold bangle'} - collection ${i+1}${i===10?' with an extended product description to verify wrapped table content':''}`, hsn: '7113', metal: i%2 ? 'Silver' : 'Gold', taxBps: 300 },
 { touchBps: i%2 ? 4800 : 9160, weightMg: 5000+i*1250, bagCount: i%3 ? 0 : 2, bagWeightMg: 150, wastageBps: 250, rateType: i%5===4 ? 'piece' : 'weight', pieces: 3, ratePaise: i%5===4 ? 25000 : i%2 ? 300000 : 50000000 }));
const total = rows => rows.reduce((sum, line) => sum+line.amountPaise+line.taxPaise, 0);
const invoice = make('invoices','INV-QA-0001',{lines, amountPaise:total(lines),paidPaise:5000000,status:'partial',dueDate:'2026-11-02',notes:'Sample document for layout verification. Pricing includes the stated tax rate. Each line is calculated in integer paise to retain exact currency precision.'});
const estimate = make('estimates','EST-QA-0001',{lines:lines.slice(0,4),amountPaise:total(lines.slice(0,4)),status:'draft',dueDate:'2026-11-10',notes:'Customer requested matching pieces with a polished finish. This estimate does not reserve stock.'});
estimate.amountPaise=Math.round(estimate.amountPaise);
const payment = make('payments','PAY-QA-0001',{invoiceId:invoice.id,amountPaise:5000000,status:'completed',method:'Bank transfer',notes:'Payment allocated against the referenced invoice. Sample transaction; no money was transferred.'});
const purchase = make('invoices','PUR-QA-0001',{type:'purchase',lines:lines.slice(0,3),amountPaise:total(lines.slice(0,3)),status:'issued',comments:[{id:'c1',text:'Weighed again on delivery; bags removed.',by:'QA reviewer',at:'2026-10-26T12:00:00Z'}]});
const rateCut = make('payments','PAY-QA-0002',{direction:'received',metal:'Gold',amountPaise:2500000,method:'Cash',fineMg:2000,cutFineMg:12500,ratePaise:998500,cutPaise:Math.round(12500*998500/1000),status:'completed'});
const plain = make('invoices','INV-QA-0002',{lines:lines.slice(0,2).map(l=>({...l,taxPaise:0,taxBps:0})),noTax:true,metal:'Gold',amountPaise:lines.slice(0,2).reduce((s,l)=>s+l.amountPaise,0),status:'issued'});
const records=[customer,invoice,estimate,payment,purchase,rateCut,plain];
for (const [filename, record] of [['invoice',invoice],['estimate',estimate],['payment-receipt',payment],['purchase-invoice',purchase],['cash-fine-rate-cut-receipt',rateCut],['without-tax-invoice',plain]]) {
 const result=await buildRecordPDF(record,company,records,'Gold',true,fonts);
 await writeFile(resolve(output,`${filename}.pdf`),Buffer.from(result.document.output('arraybuffer')));
 console.log(`${filename}: ${result.document.getNumberOfPages()} page(s)`);
}
// Print settings: two copies a sheet (Original and Duplicate on one A4), A5 pages with fewer details, and a metal stock statement.
const short = make('invoices','INV-QA-0003',{lines:lines.slice(0,3),amountPaise:total(lines.slice(0,3)),status:'issued',balance:{beforePaise:100000,beforeFineMg:2000,afterPaise:100000+total(lines.slice(0,3)),afterFineMg:9000},metal:'Gold',customerId:'customer'});
const businessDetails = { businessType:'Retailer', address:'12 Johari Bazaar', city:'Jaipur', state:'Rajasthan', pincode:'302003', phone:'+91 98290 00000', email:'accounts@example.com', gstin:'08ABCDE1234F1Z5', pan:'ABCDE1234F' };
for (const [filename, print] of [['invoice-two-a-page', { pageSize:'A4', perPage:2, copies:['Original','Duplicate'] }], ['invoice-a5-triplicate', { pageSize:'A5', perPage:1, copies:['Original','Duplicate','Triplicate'], show:['companyAddress','companyGstin','partyAddress','partyGstin','balance','signature'] }]]) {
 const result=await buildRecordPDF(short,{...company,...businessDetails,print},[...records,short],'Gold',true,fonts);
 await writeFile(resolve(output,`${filename}.pdf`),Buffer.from(result.document.output('arraybuffer')));
 console.log(`${filename}: ${result.document.getNumberOfPages()} page(s)`);
}
const metalEntries = Array.from({length: 8}, (_, i) => make('commodities',`COM-QA-${i}`,{name:i%3?'Fine Bar From Refinery':'Fine Received From Ananya Sharma',metal:'Gold',direction:i%4===3?'out':'in',weightMg:10000+i*2500,date:`2026-10-${String(i+2).padStart(2,'0')}`,paymentId:i%3?'':'PAY-1',customerName:'Ananya Sharma'}));
const check = make('commodities','COM-QA-CHECK',{name:'Stock Check',metal:'Gold',direction:'check',weightMg:40000,bookMg:38000,date:'2026-10-11'});
const metalPDF=await buildMetalStatementPDF({...company,...businessDetails},[...metalEntries,check],'Gold',{from:'2026-10-03'},true,fonts);
await writeFile(resolve(output,'metal-stock-statement.pdf'),Buffer.from(metalPDF.document.output('arraybuffer')));
for (const [filename, record] of [['stock-check',check],['invoice-igst',{...short,igst:true}]]) {
 const result=await buildRecordPDF(record,{...company,...businessDetails},[...records,short],'Gold',true,fonts);
 await writeFile(resolve(output,`${filename}.pdf`),Buffer.from(result.document.output('arraybuffer')));
}
console.log(`metal-stock-statement: ${metalPDF.document.getNumberOfPages()} page(s)`);
const ledger = [customer];
for(let i=0;i<48;i++){
 const day=String(i%24+1).padStart(2,'0');const month=i<24?'09':'10';const invoiceId=`INV-2026-${String(i+1).padStart(4,'0')}`;
 ledger.push(make('invoices',invoiceId,{date:`2026-${month}-${day}`,amountPaise:1876543+i*101,status:'partial'}));
 if(i%2===0)ledger.push(make('payments',`PAY-2026-${String(i+1).padStart(4,'0')}`,{invoiceId,date:`2026-${month}-${day}`,amountPaise:876543+i*51,status:'completed',method:'Bank transfer'}));
}
const statement=await buildCustomerStatementPDF(customer,company,ledger,{from:'2026-10-01',to:'2026-10-31'},'Gold',true,fonts);
await writeFile(resolve(output,'customer-statement.pdf'),Buffer.from(statement.document.output('arraybuffer')));
console.log(`customer-statement: ${statement.document.getNumberOfPages()} page(s)`);
const rackItems = Array.from({length: 6}, (_, i) => ({ productId: `p-${i}`, productName: `Silver Payal Chain ${i+1}`, touchBps: 6000+i*500, weightMg: 125000+i*1000 }));
const racks = [make('racks','RAC-QA-0001',{name:'A-01',qrCode:'RAC-QA-0001',rackItems,weightMg:rackItems.reduce((s,x)=>s+x.weightMg,0)}), make('racks','RAC-QA-0002',{name:'Silver Counter Back Shelf 12',qrCode:'RAC-QA-0002',rackItems:[]})];
const rackPDF=await buildRackSheetsPDF(racks,lines.map((l,i)=>({id:`p-${i}`,kind:'products',metal:'Silver'})),fonts);
await writeFile(resolve(output,'rack-labels-4x6.pdf'),Buffer.from(rackPDF.document.output('arraybuffer')));
console.log(`rack-labels-4x6: ${rackPDF.document.getNumberOfPages()} page(s)`);
for (const [w,h,m] of [[50,25,2],[25,50,2],[100,50,4]]) {
 const small=await buildRackSheetsPDF(racks,[],fonts,{w,h,m});
 await writeFile(resolve(output,`rack-labels-${w}x${h}.pdf`),Buffer.from(small.document.output('arraybuffer')));
}
console.log(output);
