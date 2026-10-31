import test from 'node:test';
import assert from 'node:assert/strict';
import { buildCustomerStatement, buildMetalStatement, statementParts } from '../src/lib/statement.ts';
import { byProductGroup, byStockGroup, gstRows, interState, lineTax, lowStock, settingsOf, suggestTouches, touchTag } from '../src/lib/types.ts';

const record = (id, kind, date, amount, extra = {}) => ({ id, code:id, kind, date, createdAt:date+'T12:00:00Z', amountPaise:amount, customerId:'c1', status:kind==='payments'?'completed':'issued', invoiceId:'i1', method:'Bank transfer', ...extra });
const records = [record('i1','invoices','2026-01-01',10000,{paidPaise:4000}),record('p1','payments','2026-01-10',4000),record('i2','invoices','2026-02-01',2500),record('p2','payments','2026-02-02',1000)];
test('a rack lists its lines by each product\'s stock groups, and the rest as no group',()=>{
 const items=[{productId:'a',touchBps:5550},{productId:'a',touchBps:5450},{productId:'a',touchBps:7000},{productId:'b',touchBps:5350}];
 const products=[{id:'a',stockGroups:[{id:'g',name:'Low touch',minTouchBps:5000,maxTouchBps:5999,minStockMg:0}]},{id:'b',stockGroups:[]}];
 assert.deepEqual(byStockGroup(items,x=>x.touchBps,products).map(x=>[x.productId,x.group?.name??null,x.lines.map(i=>i.touchBps)]),[['a','Low touch',[5550,5450]],['a',null,[7000]],['b',null,[5350]]]);
 assert.deepEqual(byStockGroup([],x=>x.touchBps,products),[]);
 assert.strictEqual(byStockGroup(items,x=>x.touchBps,products)[0].lines[0],items[0],'the form edits the rows themselves, so they are not copied');
});
test('product groups run A to Z with the ungrouped last, and low stock lists a product and its stock group apart',()=>{
 const stocks=[{touchBps:9160,weightMg:500}],chain={id:'a',code:'A',group:'Chain',minStockMg:500,stocks,stockGroups:[{id:'g',name:'Fine',minTouchBps:9000,maxTouchBps:9999,minStockMg:600}]},ring={id:'b',code:'B',group:'',minStockMg:100,stocks,stockGroups:[]},bangle={id:'c',code:'C',group:'Bangle',minStockMg:0,stocks,stockGroups:[]};
 assert.deepEqual(byProductGroup([ring,chain,bangle],p=>p.group).map(g=>[g.name,g.rows.map(p=>p.id)]),[['Bangle',['c']],['Chain',['a']],['',['b']]]);
 assert.deepEqual(lowStock([chain,ring,bangle]).map(r=>[r.key,r.label,r.held,r.min]),[['a','A',500,500],['ag','Stock group Fine',500,600]]);
});
test('rack auto-remove defaults to off, 6 months, also for settings saved before it existed',()=>{
 const none=settingsOf({}),old=settingsOf({settings:{metal:'Silver',oneMetal:true,weightDecimals:2,lowStockMail:false,mailTo:[],rackClearAfter:0,rackClearUnit:''}});
 assert.deepEqual([none.rackClear,none.rackClearAfter,none.rackClearUnit],[false,6,'months']);
 assert.deepEqual([old.metal,old.rackClear,old.rackClearAfter,old.rackClearUnit],['Silver',false,6,'months']);
 assert.equal(settingsOf({settings:{rackClear:true,rackClearAfter:45,rackClearUnit:'days'}}).rackClearAfter,45);
});
test('touch suggestions offer the latest and the heaviest, then the next 3 by weight',()=>{
 const rows=[[5000,10],[5050,90,'2026-10-01T00:00:00Z'],[5100,70],[5150,60],[5200,50],[5250,40,'2026-10-30T00:00:00Z'],[5300,30]].map(([touchBps,weightMg,addedAt])=>({touchBps,weightMg,addedAt}));
 const s=suggestTouches(rows),picks=s.sorted.slice(0,s.top);
 assert.deepEqual(picks.map(x=>x.touchBps),[5250,5050,5100,5150,5200]);
 assert.equal(touchTag(s,picks[0]),'Latest');assert.equal(touchTag(s,picks[1]),'Highest weight');assert.equal(touchTag(s,picks[2]),'');
 assert.equal(s.sorted.length,7);
 const one=suggestTouches([{touchBps:9160,weightMg:5,addedAt:'2026-10-01T00:00:00Z'},{touchBps:9250,weightMg:1}]);
 assert.equal(touchTag(one,one.sorted[0]),'Latest · Highest weight');assert.equal(one.top,4);
 const old=suggestTouches([{touchBps:9160,weightMg:5},{touchBps:9250,weightMg:9}]);
 assert.equal(old.latest,undefined);assert.equal(old.sorted[0].touchBps,9250);
 assert.equal(suggestTouches([]).sorted.length,0);
});
test('opening balance, period movement and closing reconcile in integer paise',()=>{
 const statement=buildCustomerStatement('c1',records,{from:'2026-02-01',to:'2026-02-28'});
 assert.equal(statement.openingPaise,6000);assert.equal(statement.debitPaise,2500);assert.equal(statement.creditPaise,1000);assert.equal(statement.closingPaise,7500);assert.deepEqual(statement.entries.map(e=>e.balancePaise),[8500,7500]);
});
test('does not count invoice paid totals twice',()=>{const s=buildCustomerStatement('c1',records);assert.equal(s.closingPaise,7500);assert.equal(s.creditPaise,5000)});
test('drafts, estimates, soft-deleted rows, incomplete payments and other customers are excluded',()=>{
 const extra=[record('d1','invoices','2026-01-01',99999,{status:'draft'}),record('e1','estimates','2026-01-01',99999),record('x1','invoices','2026-01-01',99999,{is_delete:true}),record('p3','payments','2026-01-01',99999,{status:'pending'}),record('i3','invoices','2026-01-01',99999,{customerId:'c2'}),record('p4','payments','2026-01-01',99999,{customerId:'c2',invoiceId:'i3'})];
 assert.equal(buildCustomerStatement('c1',[...records,...extra]).closingPaise,7500);
});
test('includes payments linked to customer invoice when customer ID is absent',()=>{
 assert.equal(buildCustomerStatement('c1',[records[0],record('px','payments','2026-01-10',1000,{customerId:''})]).closingPaise,9000);
});
test('date range boundaries are inclusive and empty periods carry opening balance',()=>{
 assert.equal(buildCustomerStatement('c1',records,{from:'2026-01-10',to:'2026-01-10'}).entries.length,1);
 const s=buildCustomerStatement('c1',records,{from:'2026-03-01',to:'2026-03-31'});assert.equal(s.entries.length,0);assert.equal(s.openingPaise,7500);assert.equal(s.closingPaise,7500);
});
test('rejects invalid dates and reversed ranges',()=>{assert.throws(()=>buildCustomerStatement('c1',records,{from:'2026-02-30'}));assert.throws(()=>buildCustomerStatement('c1',records,{from:'2026-03-01',to:'2026-02-01'}))});
test('repeated record IDs are not counted twice',()=>{assert.equal(buildCustomerStatement('c1',[...records,records[0]]).closingPaise,7500)});
test('customer opening amount starts the ledger',()=>{
 const customer={id:'c1',kind:'customers',openingPaise:-3000};
 assert.equal(buildCustomerStatement('c1',[customer,...records]).closingPaise,4500);
 assert.equal(buildCustomerStatement('c1',[customer,...records],{from:'2026-02-01'}).openingPaise,3000);
});
test('invoices precede same-day payments regardless of input order',()=>{const s=buildCustomerStatement('c1',[record('p1','payments','2026-01-01',4000),records[0]]);assert.deepEqual(s.entries.map(e=>e.balancePaise),[10000,6000])});
test('invoice types and fine, rate cut and vendor payments move amount and fine with the API signs',()=>{
 const line=(metal,fineMg)=>({metal,fineMg,amountPaise:0,taxPaise:0});
 const customer={id:'c1',kind:'customers',openingPaise:0,openingFineGoldMg:1000,openingFineSilverMg:0};
 const rows=[customer,
  record('s1','invoices','2026-03-01',10000,{type:'sales',lines:[line('Gold',2000),line('Silver',5000)]}),
  record('r1','invoices','2026-03-02',1000,{type:'sales_return',lines:[line('Gold',500)]}),
  record('pu','invoices','2026-03-03',4000,{type:'purchase',lines:[line('Silver',3000)]}),
  record('f1','payments','2026-03-04',0,{metal:'Gold',fineMg:1500,invoiceId:''}),
  record('rc','payments','2026-03-05',0,{metal:'Gold',cutFineMg:1000,ratePaise:2000,cutPaise:2000,invoiceId:''}),
  record('v1','payments','2026-03-06',4000,{direction:'paid',invoiceId:''})];
 const s=buildCustomerStatement('c1',rows);
 // Amount: +10000 sale − 1000 return − 4000 purchase + 2000 rate cut + 4000 paid to them = 11000.
 assert.equal(s.closingPaise,11000);
 // Gold: 1000 opening + 2000 − 500 − 1500 fine − 1000 rate cut = 0; silver: 5000 − 3000 = 2000.
 assert.deepEqual(s.closingFine,{goldMg:0,silverMg:2000});
 assert.deepEqual(s.entries.map(e=>[e.debitPaise,e.creditPaise]),[[10000,0],[0,1000],[0,4000],[0,0],[2000,0],[4000,0]]);
});
test('one payment with cash, fine and a rate cut moves all three',()=>{
 // Received Rs 10 cash, 0.2 g fine silver and a 0.3 g rate cut worth Rs 6: amount 0 − 1000 + 600; silver −500.
 const s=buildCustomerStatement('c1',[record('m1','payments','2026-04-01',1000,{metal:'Silver',fineMg:200,cutFineMg:300,ratePaise:2000,cutPaise:600,invoiceId:''})]);
 assert.deepEqual(s.entries.map(e=>[e.debitPaise,e.creditPaise,e.silverMg,e.goldMg]),[[600,1000,-500,0]]);
 assert.equal(s.closingPaise,-400);
});
test('statement parts split invoices from payments with their own totals',()=>{
 const {invoices,payments}=statementParts(buildCustomerStatement('c1',records));
 assert.deepEqual(invoices.entries.map(e=>e.reference),['i1','i2']);assert.equal(invoices.debitPaise,12500);
 assert.deepEqual(payments.entries.map(e=>e.reference),['p1','p2']);assert.equal(payments.creditPaise,5000);
});
test('metal stock statement runs the balance and opens with what came before the start date',()=>{
 const entry=(id,date,direction,weightMg,extra={})=>({id,code:id,kind:'commodities',metal:'Gold',name:id,date,createdAt:date+'T12:00:00Z',direction,weightMg,paymentId:'',...extra});
 const rows=[entry('a','2026-01-01','in',5000),entry('b','2026-01-05','out',2000),entry('c','2026-02-01','in',1000,{paymentId:'p1',customerName:'Ravi'}),entry('d','2026-02-02','in',9000,{metal:'Silver'}),entry('e','2026-02-03','in',7000,{is_delete:true})];
 const s=buildMetalStatement(rows,'Gold',{from:'2026-02-01'});
 assert.equal(s.openingMg,3000);assert.equal(s.closingMg,4000);assert.equal(s.inMg,1000);assert.equal(s.outMg,0);
 assert.deepEqual(s.entries.map(e=>[e.reference,e.balanceMg,e.source]),[['c',4000,'Fine payment · Ravi']]);
 // A stock check shows in the statement with both weights and the difference, and leaves the balance alone.
 const checked=buildMetalStatement([...rows,entry('f','2026-02-04','check',1000000,{bookMg:998000})],'Gold');
 const row=checked.entries.at(-1);
 assert.equal(checked.closingMg,4000);assert.equal(row.balanceMg,4000);assert.equal(row.inMg+row.outMg,0);
 assert.equal(row.source,'Physical 1,000.000 g · computer 998.000 g · difference +2.000 g');
});
test('GST is equal CGST and SGST inside the state, IGST outside',()=>{
 const line=(amountPaise,taxBps=300)=>({amountPaise,taxBps,taxPaise:0});
 assert.equal(lineTax(line(100000),false),3000);assert.equal(lineTax(line(100000),true),3000);
 assert.equal(lineTax(line(33433),false),1002);assert.equal(lineTax(line(33433),true),1003); // each half rounds to 5.01
 const rows=(amounts,igst)=>gstRows(amounts.map(a=>{const l=line(a);return {...l,taxPaise:lineTax(l,igst)}}),igst);
 assert.deepEqual(rows([100000,50000],false),[{label:'CGST 1.5%',paise:2250},{label:'SGST 1.5%',paise:2250}]);
 assert.deepEqual(rows([100000,50000],true),[{label:'IGST 3%',paise:4500}]);
 assert.deepEqual(gstRows([{...line(0,0)}],false),[]);
 const home={state:'Gujarat',gstin:'24ABCDE1234F1Z5'};
 assert.equal(interState(home,{state:'gujarat',gstin:''}),false);assert.equal(interState(home,{state:'',gstin:''}),false);
 assert.equal(interState(home,{state:'Goa',gstin:''}),true);assert.equal(interState(home,{state:'Gujarat',gstin:'27AAAAA1234F1Z5'}),true);
});
