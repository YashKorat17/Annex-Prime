<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { Tabs } from 'bits-ui';
 import { slideMark } from '$lib/slidemark';
 import { ArrowLeft, BadgeCheck, Building, Check, ChevronRight, Eye, KeyRound, LockKeyhole, LockKeyholeOpen, LogOut, Plus, Printer, Trash2 } from '@lucide/svelte';
 import { Spinner } from '$lib/components/ui/spinner';
 import { cn } from '$lib/utils';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import RateInput from './RateInput.svelte';
 import { Textarea } from '$lib/components/ui/textarea';
 import * as Card from '$lib/components/ui/card';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import SettingsCard from './SettingsCard.svelte';
 import SettingToggle from './SettingToggle.svelte';
 import CompanyPrivacy from './CompanyPrivacy.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { route, go } from '$lib/router.svelte';
 import { settingsTabsFor } from '$lib/menu';
 import { printPages, statementSheet, printPartsFor, pageCopies, pageTerms, logoOf, stateOf, printRoutesOf, canWrite, forPDF, pageParts, type Company, type FinePrint, type PagePrint, type PrintDoc, type PrintLayout, type PrintPage, type PrintSettings, type StatementPrint } from '$lib/types';
 import { api, getPrintLayouts, type Reply } from '$lib/api';
 import { printing } from '$lib/printready.svelte';
 import { desktop } from '$lib/desktop';
 import { untrack } from 'svelte';
 import { SvelteSet } from 'svelte/reactivity';
 import { roleLabel, shownUnit, toUnit, fromUnit, unitStep, hasFeature, accessLabel, dateLabel as dayOf, featureLabels, blankRecord, businessTypes, maxFirms, grams, imageSrc, printOf, statementPrintOf, textSizes, pageSizes, copyNames, printAccents, imitationMetals, metalName, metalStock, slipDefaults, type LabelSize, type Metal, type MetalSetting, type PrintAccent } from '$lib/types';
 import { patterns, upper, validPhone, validGSTIN, validEmail, title, titleWords } from '$lib/validate';
 import { autosave } from '$lib/autosave';
 import { labelPresets, marginFor, getLabelSize, setLabelSize, printLabels, printRackSheets, type LabelUse } from '$lib/labels';
 import Devices from './Devices.svelte';
 import LanguageSwitch from './LanguageSwitch.svelte';
 import ThemeSwitch from './ThemeSwitch.svelte';
 import PrintingDevices from './PrintingDevices.svelte';
 import PrintRoutesCard from './PrintRoutesCard.svelte';
 import SignaturePad from './SignaturePad.svelte';
 import StatePicker from './StatePicker.svelte';
 import LogoFrame from './LogoFrame.svelte';
 import Categories from './Categories.svelte';
 import IndustryPicker from './IndustryPicker.svelte';
 import GstSetupFields from './GstSetupFields.svelte';
 import { industries, industryByKey, industryOf, startGST, taxFree, type IndustryKey } from '$lib/industry';
 import type { GSTSetup, CodeLook } from '$lib/types';
 import { barSvg, barsOf, codeDefaults, qrUrl } from '$lib/codes';
 import { keyName, printKeyDefaults, printKeys, setPrintKey, usableKey } from '$lib/printkeys.svelte';
 import type { LogoFit } from '$lib/logofit';
 let {store, canEdit, logout}:{store:WorkspaceStore;canEdit:boolean;logout:()=>void}=$props();
 // The open tab is in the address (/settings?tab=printing), so it survives a reload and can be linked. Each tab is a column of cards,
 // one card for each feature. Settings save by themselves (autosave); account actions (username, password, delete, M-Pin,
 // another company) keep their own buttons.
 let tabs=$derived(settingsTabsFor(store.user));
 let tab=$derived(tabs.some(([v])=>v===route.query.get('tab'))?route.query.get('tab')!:tabs[0]?.[0]??'account');
 // Phones (below md): /settings lists the sections like a phone's own settings, and a section opens on its own page with a way back.
 // Wide screens keep the menu on the left beside the open section.
 let chosen=$derived(tabs.some(([v])=>v===route.query.get('tab')));
 // From the list a section opens as a new page (Back returns to the list); between sections it replaces the address.
 function open(v:string){go(`/settings?tab=${v}`,chosen);if(!chosen)scrollTo({top:0})}
 let tabLabel=$derived(tabs.find(([v])=>v===tab)?.[1]??'Settings');
 // A section is put up the first time it is opened, and stays from then on with what was typed in it: all eleven at once, ten of them
 // unseen, kept the page from opening for a second.
 const drawn=new SvelteSet<string>();
 $effect.pre(()=>{drawn.add(tab)});
 // Printing has a menu of its own (its pages), so this one narrows to icons there.
 let narrow=$derived(chosen&&tab==='printing');
 let labelSizes=$state({rack:getLabelSize('rack'),product:getLabelSize('product'),slip:getLabelSize('slip')});let busy=$state(false);let error=$state('');let bizSaved=$state(false);
 // Each section saves by itself (autosave). Something not valid shows under the section (and as a toast) and saves once it is fixed.
 const failed=(message:string)=>{toast.error(message,{id:'settings-autosave'});return message};
 const setSize=(use:LabelUse,size:LabelSize)=>{labelSizes[use]=size;setLabelSize(use,size)};
 const testLabel=(use:LabelUse)=>use==='rack'?printRackSheets([{...blankRecord('racks'),name:'A-01',code:'RAC-TEST'}],[],labelSizes.rack):printLabels([{qr:'TEST-LABEL',title:'Test label',lines:[`${labelSizes[use].w} × ${labelSizes[use].h} mm`,'AnnexOne']}],labelSizes[use]);
 // Your own sign-in name; the API refuses one someone else holds.
 let username=$state((()=>store.user?.username||'')());let nameBusy=$state(false);let nameError=$state('');
 async function saveUsername(e:SubmitEvent){e.preventDefault();nameBusy=true;nameError='';try{toast.success((await store.updateAccount(username.trim().toLowerCase())).message)}catch(err){nameError=(err as Error).message}finally{nameBusy=false}}
 // A new password signs out your other devices, so anyone using the old one is out; this device stays signed in.
 // Delete account: the password sends a code to the account's email; both lock the account for 15 days, then it goes for good.
 let del=$state({password:'',code:'',sent:false,busy:false,error:'',open:false});
 async function deleteStep(e:SubmitEvent){e.preventDefault();del.error='';del.busy=true;try{if(!del.sent){toast.success((await store.deleteCode(del.password)).message);del.sent=true}else{toast.success((await store.deleteAccount(del.password,del.code)).message,{duration:15000});go('/login')}}catch(err){del.error=(err as Error).message}finally{del.busy=false}}
 // Step 1 checks both passwords and emails a code to the account; step 2 sends them again with the code.
 const noPass={current:'',next:'',again:'',code:'',sent:false};
 let pass=$state({...noPass});let passBusy=$state(false);let passError=$state('');
 async function changePassword(e:SubmitEvent){e.preventDefault();passError='';if(pass.next!==pass.again){passError='The two new passwords do not match.';return}passBusy=true;try{if(!pass.sent){toast.success((await store.passwordCode(pass.current,pass.next)).message);pass.sent=true}else{toast.success((await store.changePassword(pass.current,pass.next,pass.code)).message);pass={...noPass}}}catch(err){passError=(err as Error).message}finally{passBusy=false}}
 let c=$derived(store.company);
 // Rounds the fine of one metal's open entries to its saved decimals (the API's /company/fine-decimals); rounding: the metal at work.
 let rounding=$state('');
 async function roundFine(metal:string){rounding=metal;try{toast.success((await store.roundOpenFine(metal)).message)}catch(err){toast.error((err as Error).message)}finally{rounding=''}}
 // Companies (owner only): register another company on this account; each has its own GSTIN, details, settings, team and books,
 // and works in gold, silver or general (no touch), as a company registered on its own does. Only the registered company has a
 // password (the account's). A company opens on a device with the M-Pin that device keeps for it, added under Devices from inside
 // that company; while it has none on this device, the switch takes the account's password.
 let firmBusy=$state(false);let firmError=$state('');
 // Its industry (IndustryPicker) and GST setup, as on registering: the GST setup follows the industry and the GSTIN until changed.
 let firmIndustry=$state<IndustryKey|''>('');let firmWorksIn=$state('');let firmCountBy=$state('g');let firmGstin=$state('');
 let firmGst=$state<GSTSetup>(startGST(industryByKey('other')!,'none'));let firmGstTouched=$state(false);
 let firmInd=$derived(industryByKey(firmIndustry));
 $effect(()=>{const ind=firmInd,has=!!firmGstin.trim();untrack(()=>{if(ind&&!firmGstTouched)firmGst=startGST(ind,has?'':'none');else if(!has&&firmGst.scheme!=='none')firmGst={...firmGst,scheme:'none'};else if(has&&firmGst.scheme==='none')firmGst={...firmGst,scheme:''}})});
 // Registering asks for the new company's own password, then a code emailed to the account confirms it (settings.rs).
 let firmCode=$state({sent:false,code:''});
 async function switchTo(id:string){try{await store.switchFirm(id)}catch(err){toast.error((err as Error).message)}}
 // Deleting a company the account added (never the registered one, nor the one open now): the account's password emails a code, and the
 // password with that code deletes it and all its data for good. Only from the registered company or a sign-in with the password.
 let firmDel=$state({id:'',password:'',code:'',sent:false,busy:false,error:''});
 const openFirmDelete=(id:string)=>{firmDel={id,password:'',code:'',sent:false,busy:false,error:''}};
 async function deleteFirmStep(e:SubmitEvent){e.preventDefault();const firm=store.firms.find(f=>f.id===firmDel.id);if(!firm)return;firmDel.error='';firmDel.busy=true
  try{if(!firmDel.sent){toast.success((await store.deleteFirmCode(firm.id,firmDel.password)).message);firmDel.sent=true}else{toast.success((await store.deleteFirm(firm.id,firmDel.password,firmDel.code)).message,{duration:10000});firmDel={id:'',password:'',code:'',sent:false,busy:false,error:''}}}
  catch(err){firmDel.error=(err as Error).message}finally{firmDel.busy=false}}
 async function register(e:SubmitEvent){e.preventDefault();firmError='';const form=e.currentTarget as HTMLFormElement;const f=Object.fromEntries(new FormData(form)) as Record<string,string>;
  if(!validPhone(f.phone)){firmError='Enter a valid phone number: 7–15 digits.';return}
  if(!validGSTIN(f.gstin)){firmError='GSTIN must be 15 characters, like 24ABCDE1234F1Z5.';return}
  if(!stateOf(f.state)){firmError='State: choose the state from the list.';return}
  if(!firmInd){firmError='Choose what kind of business it is: jewellery, clothing, catering…';return}
  if(firmInd.gold&&firmWorksIn!=='gold'&&firmWorksIn!=='silver'){firmError='A jewellery company works in gold or silver: choose one.';return}
  if(!new RegExp(patterns.username).test((f.username??'').trim().toLowerCase())){firmError='Username must be 3–30 letters, numbers, dots, hyphens or underscores, starting with a letter or number.';return}
  f.username=f.username.trim().toLowerCase();
  if((f.password??'').length<8){firmError='Give the company a password of 8 to 72 characters.';return}
  if(f.password!==f.again){firmError='The two passwords do not match.';return}
  delete f.again;
  const body={...f,industry:firmIndustry,worksIn:firmWorksIn,gst:firmGst,...(firmWorksIn==='general'?{countBy:firmCountBy}:{})};
  firmBusy=true;try{
   if(!firmCode.sent){toast.success((await store.addFirm(body)).message);firmCode={sent:true,code:''};return}
   const reply=await store.addFirm({...body,code:firmCode.code.trim()});const made=reply.data;firmCode={sent:false,code:''};
   for(const n of ['name','username','pan','password','again'])(form.elements.namedItem(n) as HTMLInputElement).value='';firmIndustry='';firmWorksIn='';firmCountBy='g';firmGstin='';firmGstTouched=false;
   toast.success(reply.message,{action:made?{label:'Switch to it',onClick:()=>void switchTo(made.id)}:undefined})}catch(err){firmError=(err as Error).message}finally{firmBusy=false}}
 async function resendFirmCode(){firmCode={sent:false,code:''};firmError='';toast.info('Check the details, then press Register company for a new code.')}
 // Print settings belong to the company: everyone's printouts and PDFs follow them. Two copies a page are always landscape.
 // Statements have their own sheet (statement), A4 portrait unless changed: the bills' sheet never turns them.
 // pages: each print page's own settings (Settings → Printing's sidebar), every page present so the form can bind to it.
 // Printouts and PDF files are two sets of the same settings (v1.74): ps is what prints, ps.pdf what a PDF that is downloaded or
 // sent looks like, when it has settings of its own (pdf.own; until then PDFs follow the printouts). pset is the one on screen.
 type FullPage=PagePrint&{fine:FinePrint};
 type PrintSet=Omit<PrintSettings,'pdf'|'page'|'pages'|'codes'|'fine'|'statement'|'orientation'>&{own?:boolean;orientation:''|'landscape';statement:StatementPrint;codes:CodeLook;fine:FinePrint;pages:Record<PrintPage,FullPage>};
 const printSet=(co:Company):PrintSet=>{const {page:_,pdf:__,...p}=$state.snapshot(printOf(co)) as PrintSettings;return {...p,orientation:p.perPage===2?'landscape':p.orientation??'',accent:p.accent??'',textSize:p.textSize??'',margin:p.margin??'',terms:p.terms??'',footer:p.footer??'',statement:statementPrintOf(co),codes:{...p.codes},fine:{...p.fine},
  pages:Object.fromEntries(printPages.map(x=>{const pg=p.pages?.[x.key]??{};return [x.key,{...pg,fine:{...pg.fine}}]})) as Record<PrintPage,FullPage>}};
 let ps=$state((()=>{const own=store.company.print?.pdf;return {...printSet(store.company),pdf:{...printSet(own?{...store.company,print:{...printOf(store.company),...own}}:store.company),own:!!own?.own}}})());
 // Printouts or PDF files (?for=pdf, beside the page's own name, so both survive a reload).
 let way=$derived<'print'|'pdf'>(route.query.get('for')==='pdf'?'pdf':'print');
 let pset=$derived<PrintSet>(way==='pdf'?ps.pdf:ps);
 // PDFs of their own start as a copy of the printouts as they are now.
 function setPdfOwn(on:boolean){if(on&&!c.print?.pdf){const {pdf:_,...now}=$state.snapshot(ps);ps.pdf={...now,own:true}}else ps.pdf.own=on;queuePrint()}
 // The print page open in Settings → Printing (?page=, so it survives a reload): General or one of printPages.
 const pageMenu:[string,string,string][]=[['general','General','What every page follows until it has its own settings'],...printPages.map(x=>[x.key,x.label,x.note] as [string,string,string])];
 // Barcodes and QR codes (Settings → Printing → General): each choice and its values; a sample of both drawn in the draft look.
 const codeChoices:[Exclude<keyof CodeLook,'dark'|'light'>,string,[string,string][]][]=[
  ['barFormat','Barcode type (a code it cannot hold prints as Code 128)',[['CODE128','Code 128'],['CODE39','Code 39'],['EAN13','EAN-13'],['EAN8','EAN-8'],['UPC','UPC'],['ITF14','ITF-14'],['codabar','Codabar']]],
  ['barText','Text under the barcode',[['show','Show'],['hide','Hide']]],
  ['barHeight','Barcode height',[['short','Short'],['normal','Normal'],['tall','Tall']]],
  ['barWidth','Bars',[['thin','Thin (thermal printers)'],['normal','Normal'],['bold','Bold (faint ink)']]],
  ['qrLevel','QR code error correction',[['L','Low (7%)'],['M','Medium (15%)'],['Q','Good (25%)'],['H','High (30%, a logo or wear)']]],
  ['qrStyle','QR code shape',[['square','Squares'],['rounded','Rounded'],['dots','Dots']]],
  ['qrText','Text under a downloaded QR code',[['show','Show'],['hide','Hide']]],
  ['quiet','Clear edge around codes',[['0','None'],['1','Small'],['2','Normal'],['4','Wide']]],
 ];
 let barSample=$state('');
 $effect(()=>{if(!drawn.has('printing'))return;const l=$state.snapshot(pset.codes);void barsOf('PRD-0007',undefined,l).then(b=>barSample=b?barSvg(b,l):'')});
 // The shortcut being set (Print shortcuts): the next key press with Ctrl or Alt, or a function key, becomes it.
 let keyFor=$state<''|'print'|'direct'>('');
 function takeKey(e:KeyboardEvent){if(!keyFor)return;e.preventDefault();e.stopPropagation();if(e.key==='Escape'){keyFor='';return}const name=keyName(e);if(!name)return;
  if(!usableKey(name)){toast.error('Use Ctrl or Alt with a key, or a function key (F1–F12), so typing never prints.');return}
  const other=keyFor==='print'?printKeys.direct:printKeys.print;if(name===other){toast.error(`${name} is already the other print shortcut.`);return}
  setPrintKey(keyFor,name);keyFor='';toast.success(`${name} saved for this computer`)}
 // Labels (racks, products) are printed, never sent as a document: the PDFs' list leaves them out.
 let pagesShown=$derived(way==='pdf'?pageMenu.filter(([k])=>!printPages.find(x=>x.key===k)?.onLabel):pageMenu);
 let printPage=$derived(pagesShown.some(([k])=>k===route.query.get('page'))?route.query.get('page')!:'general');
 const openPage=(key:string,to=way)=>go(`/settings?tab=printing${to==='pdf'?'&for=pdf':''}${key==='general'?'':`&page=${key}`}`,true);
 // The look a page or General prints with (the look snippet binds to either).
 // The logo is not one of them: it is the business's own (Business), the same on every page.
 type LookFields=Pick<PagePrint,'pageSize'|'orientation'|'perPage'|'margin'|'textSize'|'copies'|'show'|'accent'|'signImage'|'signLabel'|'terms'|'footer'>&{fine:FinePrint};
 // Its own settings start as a copy of what the page printed with until now: General, on the statements' sheet for a statement.
 function setOwn(key:PrintPage,on:boolean){const pg=pset.pages[key];
  if(on&&!pg.own){const co={...c,print:{...(way==='pdf'?printInput().pdf:printInput()),pages:undefined,pdf:undefined} as PrintSettings};const eff=printPages.find(x=>x.key===key)?.statement?statementSheet(co).print!:printOf(co);
   Object.assign(pg,{pageSize:eff.pageSize,orientation:eff.perPage===2?'landscape':eff.orientation??'',perPage:eff.perPage,margin:eff.margin??'',textSize:eff.textSize??'',copies:[...eff.copies],show:key==='delivery'?[...new Set([...eff.show,...slipDefaults])]:[...eff.show],accent:eff.accent??'',signImage:eff.signImage??'',signLabel:eff.signLabel??'',terms:eff.terms??'',footer:eff.footer??'',fine:{...eff.fine}})}
  pg.own=on;queuePrint()}
 // Layouts AnnexOne Desktop made (and the built-in labels), for a page's Instant Print; they reload when the company's printing changes.
 let layouts=$state<PrintLayout[]>([]);let layoutsLoaded=$state(false);
 $effect(()=>{void store.changes.printing;if(tab!=='printing'||!hasFeature('printing'))return;untrack(()=>void getPrintLayouts().then(r=>{layouts=r.data??[];layoutsLoaded=true}).catch(()=>{layoutsLoaded=true}))});
 // The company's label APIs (/apis), to attach one to a page: those on the module the page prints. apiPick: the one chosen on screen
 // before it has a layout; once a layout is chosen, its own type names the API.
 let labelApis=$state<{name:string;slug:string;kind:string}[]>([]);let apiPick=$state<Partial<Record<PrintPage,string>>>({});
 $effect(()=>{void store.changes.apis;if(tab!=='printing'||!hasFeature('layouts')||!canWrite(store.user?.role??'','printing'))return;untrack(()=>void api<Reply<typeof labelApis>>('/apis').then(r=>labelApis=r.data??[]).catch(()=>{}))});
 const pageKinds:Record<PrintPage,string>={'invoice-tax':'invoices',invoice:'invoices',retail:'retail',delivery:'invoices',estimates:'estimates',orders:'orders',payments:'payments',works:'works',racks:'racks',products:'products',statement:'customers',employee:'employees'};
 const apisFor=(key:PrintPage)=>labelApis.filter(x=>x.kind===pageKinds[key]);
 const layoutType=(id?:string)=>layouts.find(l=>l.id===id)?.type??'';
 const apiOf=(pg:PagePrint,key:PrintPage)=>{const t=layoutType(pg.layoutId);return t.startsWith('api:')?t:apiPick[key]??''};
 // The kind of printer a page's Instant Print goes to (label, receipt or document, as AnnexOne Desktop reports it): the page's own
 // computer and printer, else its document's route (Printing & I/O Devices), else the default computer's default printer. A label or
 // receipt printer takes no sheet, so the page's paper, orientation, margins and text size are not offered for it.
 const docOfPage=(key:PrintPage):PrintDoc=>key==='payments'?'payment':key==='statement'||key==='employee'?'statement':key==='racks'||key==='products'?'label':'invoice';
 function printerKind(key:PrintPage){const pg=ps.pages[key],route=printRoutesOf(c)[docOfPage(key)],list=printing.devices,id=pg.deviceId||route.deviceId;
  const dev=list.find(d=>d.id===id)??list.find(d=>d.connected&&d.isDefault)??list.find(d=>d.connected);const name=(pg.deviceId?pg.printer:route.printer)||dev?.defaultPrinter;
  return dev?.printers?.find(x=>x.name===name)?.kind??''}
 let printBusy=$state(false);let printError=$state('');let printSaved=$state(false);
 // A sample invoice with the settings as they are on screen, saved or not, in a new tab opened by the click itself.
 let previewing=$state(false);
 const ordered=(list?:string[])=>copyNames.filter(x=>(list??[]).includes(x));
 // The logo is saved with the business details, never with the print settings.
 const setInput=<T extends PrintSet>({logoImage:_,...snap}:T)=>({...snap,copies:ordered(snap.copies),pages:Object.fromEntries(Object.entries(snap.pages).map(([k,{logoImage:__,...p}])=>[k,{...p,copies:p.own?ordered(p.copies):undefined,prints:p.prints?Math.round(p.prints):undefined}]))});
 // The PDFs' settings are sent once they were given some: until then there is nothing of theirs to keep.
 const printInput=()=>{const {pdf,...snap}=$state.snapshot(ps);return {...setInput(snap),...(pdf.own||c.print?.pdf?{pdf:setInput(pdf)}:{})}};
 async function preview(page:PrintPage|'general'='general'){const tab=window.open('','_blank');previewing=true;printError='';try{const {previewPrintPDF}=await import('$lib/pdf');const draft={...c,print:printInput() as PrintSettings};await previewPrintPDF(way==='pdf'?forPDF(draft):draft,store.metal,tab,page)}catch(err){tab?.close();printError=(err as Error).message}finally{previewing=false}}
 const accents=Object.entries(printAccents) as [PrintAccent,{label:string;rgb:[number,number,number]}][];
 // Working settings (metal, weight decimals, low-stock emails, rack auto-remove) also belong to the company.
 const saved=(()=>store.settings)();
 let mode=$state<'both'|Metal>(saved.oneMetal?saved.metal:'both');let opensIn=$state<Metal>(saved.metal);
 // Every metal and how its weights show. Any metal, Gold and Silver too, can be removed while nothing holds it; at least one stays.
 // Gold and Silver keep their names and are precious; added ones (precious or imitation, such as Brass) can be renamed until something uses them.
 let metalRows=$state<MetalSetting[]>(saved.metals.map(m=>({...m})));
 let metalNames=$derived(metalRows.map(m=>titleWords(m.name)).filter(Boolean));
 const builtIn=(m:MetalSetting)=>m.name==='Gold'||m.name==='Silver';
 function addMetal(name='',type:MetalSetting['type']='precious'){metalRows.push({name,type,unit:'g',decimals:metalRows[0]?.decimals??3})}
 // The metals something holds (a record, a party's balance), as the server says when their settings open; until it has answered, all
 // of them. Metal stock is on the company itself.
 let metalsUsed=$state<string[]|null>(null);
 $effect(()=>{if(tab==='working')untrack(()=>void api<Reply<string[]>>('/company/metals').then(r=>metalsUsed=r.data).catch(()=>{/* none can be renamed or removed */}))});
 const inUse=(name:string)=>saved.metals.some(m=>m.name===name)&&(metalStock(c,name)!==0||(metalsUsed?.includes(name)??true));
 function addImitation(){for(const n of imitationMetals)if(!metalNames.some(x=>x.toLowerCase()===n.toLowerCase()))addMetal(n,'imitation')}
 // The working month and day a new employee cost estimate starts with; blank: 26 days and 8 hours.
 let workDays=$state<number|undefined>(saved.workDays||undefined);let workHours=$state<number|undefined>(saved.workMinutes?saved.workMinutes/60:undefined);
 // Customer dues: the days, and the least amount (₹) and fine (g) owed that call for a notification.
 let dueOn=$state(!!saved.dueAlert);let dueDays=$state<number|undefined>(saved.dueDays||30);let dueRupees=$state<number|undefined>(saved.dueMinPaise?saved.dueMinPaise/100:undefined);
 let dueGrams=$state<number|undefined>(saved.dueMinFineMg?saved.dueMinFineMg/1000:undefined);let dueMail=$state(!!saved.dueMail);
 let lowMail=$state(saved.lowStockMail);let mailTo=$state(saved.mailTo.join(', '));let setBusy=$state(false);let setError=$state('');
 // Annex Ecosystem: invoices go to and come from other companies on AnnexOne unless turned off.
 let aesSend=$state(!saved.aesSendOff);let aesReceive=$state(!saved.aesReceiveOff);
 // How a received invoice is accepted: a click, or a signature (the person's saved one, else drawn there and then).
 let aesAccept=$state<''|'sign'>(saved.aesAccept==='sign'?'sign':'');
 // Retail bills: With tax or Without tax, where a new one starts.
 let retailNoTax=$state(!!saved.retailNoTax);
 // GST setup (Business → GST): saved once changed here (gstOwn); until then it is the industry's and follows a change of industry.
 let gstOwn=$state(!!saved.gst);let gst=$state<GSTSetup>(saved.gst??untrack(()=>startGST(industryOf(c))));
 let industry=$derived(industryOf(c));
 $effect(()=>{const ind=industry;untrack(()=>{if(!gstOwn)gst=startGST(ind,gst.scheme)})});
 // Industries this company may move to: jewellery while it has a metal with touch, any other while it works in General.
 let precious=$derived(saved.metals.some(m=>m.type!=='imitation'));
 let industryChoices=$derived(industries.filter(i=>!!i.gold===precious));
 // Rack weights are typed in the unit of the metal the app is in (Settings → Metals), g or kg, as this page opened.
 const rackUnit=shownUnit();
 // Low rack alert: the default weight; blank is no alert.
 let rackLow=$state<number|undefined>(saved.rackLowMg?toUnit(saved.rackLowMg,rackUnit):undefined);
 // Nearest touch range (%) for temporary-rack refills; default is 3%.
 let refillRange=$state<number|undefined>((saved.rackRefillRangeBps&&saved.rackRefillRangeBps>0?saved.rackRefillRangeBps:300)/100);
 // Rack auto-remove: the weight, and 1, 2, 6 or 12 months or a number of days.
 let rackClear=$state(saved.rackClear);let rackGrams=$state<number|undefined>(saved.rackClearMg?toUnit(saved.rackClearMg,rackUnit):undefined);
 let rackTime=$state(saved.rackClearUnit==='days'?'days':String(saved.rackClearAfter));let rackDays=$state<number|undefined>(saved.rackClearUnit==='days'?saved.rackClearAfter:30);
 const rackTimes=[['1','1 month'],['2','2 months'],['6','6 months'],['12','12 months'],['days','Days']];
 let rackWait=$derived(rackTime==='days'?`${rackDays||0} day${rackDays===1?'':'s'}`:rackTimes.find(([v])=>v===rackTime)?.[1]);
 // Product auto-remove (v1.67): the same choices for a product's own stock lines; a product's form can set its own weight.
 let prodClear=$state(!!saved.productClear);let prodGrams=$state<number|undefined>(saved.productClearMg?toUnit(saved.productClearMg,rackUnit):undefined);
 let prodTime=$state(saved.productClearUnit==='days'?'days':String(saved.productClearAfter||6));let prodDays=$state<number|undefined>(saved.productClearUnit==='days'?saved.productClearAfter:30);
 let prodWait=$derived(prodTime==='days'?`${prodDays||0} day${prodDays===1?'':'s'}`:rackTimes.find(([v])=>v===prodTime)?.[1]);
 const toggle=(list:string[],key:string,on:boolean)=>on?[...list,key]:list.filter(x=>x!==key);
 const sample=(n:number)=>`${(12345.678).toLocaleString('en-IN',{minimumFractionDigits:n,maximumFractionDigits:n})} g`;
 async function uploadSign(e:Event,p:LookFields){const input=e.currentTarget as HTMLInputElement;const file=input.files?.[0];if(!file)return;printBusy=true;printError='';try{p.signImage=await store.addImage(file,'signatures');queuePrint()}catch(err){printError=failed((err as Error).message)}finally{printBusy=false;input.value=''}}
 // The business's logo (Business) prints at the top left of every document, beside its name, whatever page it is.
 // After an upload, LogoFrame shows how much of it prints at what size; its height and the part shown save with the logo.
 let logoBusy=$state(false);let logoError=$state('');let logoNew=$state(false);
 async function setLogo(id:string,fit?:LogoFit){logoBusy=true;logoError='';try{toast.success((await store.updateLogo(id,fit)).message)}catch(err){logoError=failed((err as Error).message)}finally{logoBusy=false}}
 async function uploadLogo(e:Event){const input=e.currentTarget as HTMLInputElement;const file=input.files?.[0];if(!file)return;logoBusy=true;logoError='';try{await setLogo(await store.addImage(file,'logos'));logoNew=!logoError}catch(err){logoError=failed((err as Error).message)}finally{logoBusy=false;input.value=''}}
 // A sample invoice with the logo framed as it is being set, before it is saved.
 function previewLogo(fit?:LogoFit){const tab=window.open('','_blank');previewing=true;printError='';import('$lib/pdf').then(({previewPrintPDF})=>previewPrintPDF({...c,print:printInput() as PrintSettings,logoFit:fit},store.metal,tab,'general')).catch(err=>{tab?.close();logoError=failed((err as Error).message)}).finally(()=>previewing=false)}
 const logoDetails=$derived([c.address,[c.city,c.state].filter(Boolean).join(', '),c.phone?`Phone ${c.phone}`:'',c.gstin?`GSTIN ${c.gstin}`:''].filter(x=>x?.trim()).join(' · '));
 // A signature drawn on the pad is stored like an uploaded one and goes on documents at once.
 // padFor: whose pad is open, General's or a page's.
 let padFor=$state('');let mySignPad=$state(false);
 async function drawnSign(file:File,p:LookFields){p.signImage=await store.addImage(file,'signatures');padFor='';queuePrint()}
 async function savePrint(){printError='';printSaved=false;
  for(const [set,where] of [[ps,''],...(ps.pdf.own?[[ps.pdf,'PDF files · ']]:[])] as [PrintSet,string][]){
   if(!set.copies.length){printError=failed(`${where}Choose at least one copy to print.`);return}
   const bare=printPages.find(x=>set.pages[x.key].own&&!set.pages[x.key].copies?.length);if(bare){printError=failed(`${where}${bare.label}: choose at least one copy to print.`);return}
   const many=printPages.find(x=>{const n=set.pages[x.key].prints;return n!=null&&String(n)!==''&&!(Number.isInteger(n)&&n>=1&&n<=99)});if(many){printError=failed(`${where}${many.label}: prints each time are 1 to 99.`);return}
   const odd=[set,...printPages.filter(x=>set.pages[x.key].own).map(x=>set.pages[x.key])].find(x=>x.pageSize==='Custom'&&!(Number(x.fine.widthMm)>=50&&Number(x.fine.widthMm)<=900&&Number(x.fine.heightMm)>=50&&Number(x.fine.heightMm)<=1500));
   if(odd){printError=failed(`${where}A custom page is 50 to 900 mm wide and 50 to 1500 mm high.`);return}
   if(set.perPage===2)set.orientation='landscape';if(set.statement.perPage===2)set.statement.orientation='landscape';
   for(const x of printPages)if(set.pages[x.key].perPage===2)set.pages[x.key].orientation='landscape';
  }
  printBusy=true;try{await store.updatePrint(printInput() as PrintSettings);printSaved=true}catch(err){printError=failed((err as Error).message)}finally{printBusy=false}}
 const queuePrint=autosave(savePrint);
 let setSaved=$state(false);
 async function saveSettings(){setError='';setSaved=false;const emails=mailTo.split(',').map(x=>x.trim()).filter(Boolean);
  const stop=(message:string)=>{setError=failed(message)};
  if(emails.some(x=>!validEmail(x))||emails.length>5){stop('Enter up to 5 valid email addresses with supported domains (Gmail, Yahoo, Microsoft, anxme.in), separated by commas.');return}
  const days=rackTime==='days';if(rackClear&&(!((rackGrams||0)>=0.001)||(days&&!(Number.isInteger(rackDays)&&rackDays!>=1&&rackDays!<=3650)))){stop('Enter a weight above zero and, for days, 1 to 3650.');return}
  if((rackLow||0)<0){stop('Enter a low rack weight of zero or more.');return}
  const rfPct=refillRange==null||String(refillRange)===''?3:Number(refillRange);
  if(!Number.isFinite(rfPct)||rfPct<=0||rfPct>50){stop('Nearest purity range must be between 0.01% and 50%.');return}
  const pDays=prodTime==='days';if(prodClear&&(!((prodGrams||0)>=0.001)||(pDays&&!(Number.isInteger(prodDays)&&prodDays!>=1&&prodDays!<=3650)))){stop('Product auto-remove: enter a weight above zero and, for days, 1 to 3650.');return}
  if(dueOn&&!(Number.isInteger(dueDays)&&dueDays!>=1&&dueDays!<=3650)){stop('Customer dues: enter 1 to 3650 days.');return}
  if((dueRupees||0)<0||(dueGrams||0)<0){stop('Customer dues: enter an amount and fine of zero or more.');return}
  if((workDays&&!(Number.isInteger(workDays)&&workDays>=1&&workDays<=31))||(workHours&&!(workHours>=0.5&&workHours<=24))){stop('Working days are 1–31 a month and working hours ½–24 a day.');return}
  const metals=metalRows.map(m=>({...m,name:titleWords(m.name)}));
  if(!metals.length){stop('Keep at least one metal.');return}
  if(metals.some(m=>!metalName.test(m.name))){stop('A metal is named in 2–30 letters, digits, spaces or hyphens, starting with a letter.');return}
  if(new Set(metals.map(m=>m.name.toLowerCase())).size!==metals.length){stop('Two metals have the same name.');return}
  // A removed metal the app opened in gives way to the first one left.
  const metal=mode==='both'?(metals.some(m=>m.name===opensIn)?opensIn:metals[0].name):mode;if(!metals.some(m=>m.name===metal)){stop('Choose the metal the app opens in from the list.');return}
  setBusy=true;try{(await store.updateSettings({metal,oneMetal:mode!=='both',weightDecimals:metals[0].decimals,metals,lowStockMail:lowMail,mailTo:emails,rackClear,rackClearMg:fromUnit(rackGrams,rackUnit),rackClearAfter:days?rackDays||30:Number(rackTime),rackClearUnit:days?'days':'months',rackLowMg:fromUnit(rackLow,rackUnit),rackRefillRangeBps:Math.round(rfPct*100),productClear:prodClear,productClearMg:fromUnit(prodGrams,rackUnit),productClearAfter:pDays?prodDays||30:Number(prodTime),productClearUnit:pDays?'days':'months',aesSendOff:!aesSend,aesReceiveOff:!aesReceive,workDays:workDays||0,workMinutes:Math.round((workHours||0)*60),
   dueAlert:dueOn,dueDays:dueDays||30,dueMinPaise:Math.round((dueRupees||0)*100),dueMinFineMg:Math.round((dueGrams||0)*1000),dueMail,retailNoTax,aesAccept,...(gstOwn?{gst}:{})}));setSaved=true}catch(err){stop((err as Error).message)}finally{setBusy=false}}
 const queueSettings=autosave(saveSettings);
 // Business details, with the bank account and UPI ID that bills, estimates and orders print as Pay to; a bank left blank is none.
 // They save by themselves when a field is left; a field not filled in right is named and nothing saves until it is.
 let bizForm=$state<HTMLFormElement|null>(null);
 // States are picked from the list (StatePicker); the register form keeps its own.
 let bizState=$state((()=>store.company.state??'')());let firmState=$state((()=>store.company.state??'')());
 async function saveBusiness(){const form=bizForm;if(!form)return;error='';bizSaved=false;const stop=(message:string)=>{error=failed(message)};
  const bad=form.querySelector<HTMLInputElement|HTMLSelectElement>(':invalid');
  if(bad){stop(`${bad.closest('label')?.querySelector('.label')?.textContent??'A field'}: ${bad.validationMessage}`);return}
  const {bankName='',bankHolder='',bankAccount='',bankIfsc='',bankBranch='',upi='',...f}=Object.fromEntries(new FormData(form)) as Record<string,string>;
  if(!validPhone(f.phone)){stop('Enter a valid business phone number: 7–15 digits.');return}
  if(!validGSTIN(f.gstin)){stop('GSTIN must be 15 characters, like 24ABCDE1234F1Z5.');return}
  if(!stateOf(f.state)){stop('State: choose the state from the list.');return}
  const bank={name:bankName.trim(),holder:bankHolder.trim(),account:bankAccount.replace(/\s+/g,''),ifsc:bankIfsc.trim().toUpperCase(),branch:bankBranch.trim()};
  if(bank.account&&!/^[0-9]{6,20}$/.test(bank.account)){stop('An account number is 6 to 20 digits.');return}
  if(bank.ifsc&&!/^[A-Z]{4}0[A-Z0-9]{6}$/.test(bank.ifsc)){stop('An IFSC is 11 characters, like SBIN0001234.');return}
  if(upi.trim()&&!/^[a-zA-Z0-9._-]{2,64}@[a-zA-Z0-9.]{2,64}$/.test(upi.trim())){stop('Enter a UPI ID like shop@okaxis, or leave it blank.');return}
  busy=true;try{await store.updateCompany({...c,...f,bank,upi:upi.trim()});bizSaved=true}catch(err){stop((err as Error).message)}finally{busy=false}}
 const queueBusiness=autosave(saveBusiness);
</script>
<!-- How a metal is counted: weight in g or kg, or, an imitation metal such as General, pieces (bills take pieces and a rate per piece). -->
{#snippet unitPick(m:MetalSetting)}<NativeSelect class="w-full" aria-label="Count by" value={m.type==='imitation'&&m.qty==='pcs'?'pcs':m.unit} onchange={e=>{const v=e.currentTarget.value;if(v==='pcs'){m.qty='pcs';m.unit='g'}else{m.qty=undefined;m.unit=v as MetalSetting['unit']}}}><option value="g">Weight in grams (g)</option><option value="kg">Weight in kilograms (kg)</option>{#if m.type==='imitation'}<option value="pcs">Pieces (pcs)</option>{/if}</NativeSelect>{/snippet}
{#snippet look(p:LookFields,key:string,general:boolean,printer='')}
   {#if printer==='label'||printer==='receipt'}<SettingsCard>
    {@render head('Paper and layout',`This page prints on a ${printer} printer, which takes no sheet: page size, orientation, copies on one page, margins and text size are not used for it. Instant Print below prints with a ${printer==='label'?'label':'receipt'} layout made in AnnexOne Desktop; choose another printer to set a sheet.`)}
   </SettingsCard>
   {:else}<SettingsCard>
    {@render head(general?'Paper and layout':'Paper and layout of this page',general?'The sheet, which way it lies, how many copies share it, the room around the edges and the size of the text. Every page without its own settings follows it; statements lie on their own sheet below.':'The sheet of this page alone, which way it lies, how many copies share it, the margins and the size of the text.')}
    <div class="grid gap-4 sm:grid-cols-2">
     <label class="grid gap-1.5"><span class="label">Page size</span><NativeSelect class="w-full" bind:value={p.pageSize}>{#each pageSizes as s}<option value={s}>{s}{s==='A4'?' (210 × 297 mm)':s==='A5'?' (148 × 210 mm)':s==='Letter'?' (8.5 × 11 in)':' (8.5 × 14 in)'}</option>{/each}<option value="Custom">Custom size</option></NativeSelect></label>
     {#if p.pageSize==='Custom'}<div class="grid grid-cols-2 gap-2"><label class="grid gap-1.5"><span class="label">Width (mm)</span><Input type="number" min="50" max="900" step="0.1" bind:value={p.fine.widthMm}/></label><label class="grid gap-1.5"><span class="label">Height (mm)</span><Input type="number" min="50" max="1500" step="0.1" bind:value={p.fine.heightMm}/></label></div>{/if}
     <div class="grid gap-1.5"><span class="label">Copies on one page</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={String(p.perPage)} onValueChange={v=>{if(!v)return;const n=Number(v) as 1|2;p.perPage=n;if(n===2)p.orientation='landscape';queuePrint()}} aria-label={`${key} copies on one page`}>{#each [[1,'One a page'],[2,'Two side by side (landscape)']] as [n,label] (n)}<ToggleGroup.Item value={String(n)}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
     <!-- Two copies a page lie side by side, so the page is landscape; one a page lies either way. -->
     <div class="grid gap-1.5"><span class="label">Page orientation</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={p.orientation??''} onValueChange={v=>{p.orientation=v as ''|'landscape';queuePrint()}} aria-label={`${key} page orientation`}>{#each [['','Portrait'],['landscape','Landscape']] as [value,label] (value)}<ToggleGroup.Item {value} disabled={p.perPage===2&&value===''} title={p.perPage===2&&value===''?'Two copies on one page always print landscape':undefined}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>{#if p.perPage===2}<span class="label">Two copies on one page always print landscape. A bill with too many lines for half a page prints one a page, portrait, using the full page.</span>{/if}</div>
     <div class="grid gap-1.5"><span class="label">Margins</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={p.margin??''} onValueChange={v=>{p.margin=v as ''|'narrow'|'wide';queuePrint()}} aria-label={`${key} margins`}>{#each [['narrow','Narrow'],['','Normal'],['wide','Wide']] as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
     <div class="grid gap-1.5 sm:col-span-2"><span class="label">Text size</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={p.textSize??''} onValueChange={v=>{p.textSize=v as typeof p.textSize;queuePrint()}} aria-label={`${key} text size`}>{#each textSizes as [value,label,scale] (value)}<ToggleGroup.Item {value}><span style={`font-size: ${scale*0.875}rem`}>{label}</span></ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
    </div>
   </SettingsCard>{/if}
   {#if general}   <SettingsCard>
    {@render head('Statements','Customer, employee, settled and metal stock statements, and reports such as low stock, print on their own sheet: A4 portrait unless changed here, whatever invoices and payments use. Their details, colour and signature are the ones below; the logo is the business’s. Instant Print of a statement opens on this sheet.')}
    <div class="grid gap-4 sm:grid-cols-2">
     <label class="grid gap-1.5"><span class="label">Page size</span><NativeSelect class="w-full" bind:value={pset.statement.pageSize}>{#each pageSizes as s}<option value={s}>{s}{s==='A4'?' (210 × 297 mm)':s==='A5'?' (148 × 210 mm)':s==='Letter'?' (8.5 × 11 in)':' (8.5 × 14 in)'}</option>{/each}</NativeSelect></label>
     <div class="grid gap-1.5"><span class="label">Copies on one page</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={String(pset.statement.perPage)} onValueChange={v=>{if(!v)return;pset.statement.perPage=Number(v) as 1|2;pset.statement.orientation=v==='2'?'landscape':'';queuePrint()}} aria-label="Statement copies on one page">{#each [[1,'One a page'],[2,'Two side by side (landscape)']] as [n,label] (n)}<ToggleGroup.Item value={String(n)}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
     <div class="grid gap-1.5"><span class="label">Page orientation</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={pset.statement.orientation??''} onValueChange={v=>{pset.statement.orientation=v as ''|'landscape';queuePrint()}} aria-label="Statement page orientation">{#each [['','Portrait'],['landscape','Landscape']] as [value,label] (value)}<ToggleGroup.Item {value} disabled={pset.statement.perPage===2&&value===''} title={pset.statement.perPage===2&&value===''?'Two copies on one page always print landscape':undefined}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>{#if pset.statement.orientation==='landscape'&&pset.statement.perPage===1}<span class="label text-amber-700">A statement is made for portrait; landscape stretches its columns across the sheet.</span>{/if}</div>
     <div class="grid gap-1.5"><span class="label">Margins</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={pset.statement.margin??''} onValueChange={v=>{pset.statement.margin=v as ''|'narrow'|'wide';queuePrint()}} aria-label="Statement margins">{#each [['narrow','Narrow'],['','Normal'],['wide','Wide']] as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
     <div class="grid gap-1.5 sm:col-span-2"><span class="label">Text size</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={pset.statement.textSize??''} onValueChange={v=>{pset.statement.textSize=v as typeof pset.statement.textSize;queuePrint()}} aria-label="Statement text size"><ToggleGroup.Item value="">As invoices</ToggleGroup.Item>{#each textSizes as [value,label,scale] (value)}<ToggleGroup.Item value={value||'normal'}><span style={`font-size: ${scale*0.875}rem`}>{label}</span></ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
    </div>
   </SettingsCard>
   {/if}
   <div class={['grid min-w-0 gap-4',pageCopies(key as PrintPage|'general')&&'lg:grid-cols-2']}>
    {#if pageCopies(key as PrintPage|'general')}<SettingsCard>
     {@render head('Copies','Which copies print, each marked at the top. Statements and vouchers print once.')}
     <div class="flex flex-wrap gap-4">{#each copyNames as name}<SettingToggle box checked={(p.copies??[]).includes(name)} onCheckedChange={on=>p.copies=toggle(p.copies??[],name,on)}>{name}</SettingToggle>{/each}</div>
    </SettingsCard>{/if}
    <SettingsCard>
     {@render head('Colour','The document’s title, the rule under the header and the table heads.')}
     <ToggleGroup.Root type="single" variant="outline" size="sm" value={p.accent??''} onValueChange={v=>{p.accent=v as typeof p.accent;queuePrint()}} aria-label={`${key} print colour`}>{#each accents as [value,a] (value)}<ToggleGroup.Item {value}><span class="size-3.5 rounded-full border" style={`background: rgb(${a.rgb.join(',')})`}></span>{a.label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
    </SettingsCard>
   </div>
   <SettingsCard>
    {@render head('Details to show',general?'What printouts carry about the business, the party and the document. Each page lists only the details it prints.':'The details this page prints, about the business, the party and the document. The others are not on it.')}
    <div class="grid gap-4 md:grid-cols-3">{#each printPartsFor(key as PrintPage|'general') as [group,parts]}<div class="grid content-start gap-2 rounded-md border p-3"><span class="font-medium">{group}</span>{#each parts as [part,label]}<SettingToggle box checked={(p.show??[]).includes(part)} onCheckedChange={on=>p.show=toggle(p.show??[],part,on)}>{label}</SettingToggle>{/each}</div>{/each}</div>
   </SettingsCard>
   <SettingsCard>
    {@render head('Authorised signature','A photo or scan of the signature (or stamp) on white, or sign on the pad with a finger, pen or mouse. Without one, printouts leave a line to sign on. The logo is under Business, the same on every page.')}
    <div class="grid h-24 w-48 place-items-center rounded-md border bg-white">{#if p.signImage}<img src={imageSrc(p.signImage)} alt="Authorised signature" class="max-h-20 max-w-44 object-contain"/>{:else}<span class="label">No signature image</span>{/if}</div>
    <label class="grid max-w-sm gap-1.5"><span class="label">Signature label</span><Input bind:value={p.signLabel} maxlength={60} placeholder="Authorised Signatory"/></label>
    <div class="flex flex-wrap gap-2"><label class="inline-flex cursor-pointer items-center gap-2 rounded-md border px-3 py-1.5 text-sm hover:bg-muted"><input type="file" accept="image/*" class="sr-only" onchange={e=>uploadSign(e,p)}/>{p.signImage?'Change signature':'Upload signature'}</label><Button variant="outline" onclick={()=>padFor=padFor===key?'':key}>{padFor===key?'Close signature pad':'Draw signature'}</Button>{#if p.signImage}<Button variant="ghost" onclick={()=>{p.signImage='';queuePrint()}}>Remove</Button>{/if}</div>
    {#if !(p.show??[]).includes('signature')}<p class="label text-amber-700">“Authorised signature” is not ticked under Details to show, so {general?'pages that follow General print':'this page prints'} no signature.</p>{/if}
   </SettingsCard>
   {#if padFor===key}<SignaturePad save={f=>drawnSign(f,p)} cancel={()=>padFor=''}/>{/if}
   <SettingsCard>
    {@render head(pageTerms(key as PrintPage|'general')?'Terms and footer':'Footer',pageTerms(key as PrintPage|'general')?'Terms print under the totals of sales bills, retail bills, estimates and orders; the footer line prints at the foot of every page of every document.':'The footer line prints at the foot of every page.')}
    {#if pageTerms(key as PrintPage|'general')}<label class="grid gap-1.5"><span class="label">Terms and conditions (up to 16 lines)</span><Textarea bind:value={p.terms} maxlength={1500} rows={4} placeholder={'Goods once sold will not be taken back.\nSubject to local jurisdiction.'}/></label>{/if}
    <label class="grid gap-1.5"><span class="label">Footer line</span><Input bind:value={p.footer} maxlength={150} placeholder="Thank you for your business"/></label>
   </SettingsCard>
   <SettingsCard>
    {@render head('Fine settings','Small changes in millimetres and per cent. A box left empty follows the choices above.')}
    <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
     {#if printer!=='label'&&printer!=='receipt'}
      {#each [['topMm','Top margin (mm)'],['bottomMm','Bottom margin (mm)'],['leftMm','Left margin (mm)'],['rightMm','Right margin (mm)']] as [k,label] (k)}<label class="grid gap-1.5"><span class="label">{label}</span><Input type="number" min="0" max="80" step="0.5" placeholder="As Margins" bind:value={(p.fine as Record<string,number|undefined>)[k]}/></label>{/each}
      <label class="grid gap-1.5"><span class="label">Text (% of the chosen size)</span><Input type="number" min="60" max="160" step="1" placeholder="100" bind:value={p.fine.textPct}/></label>
      <label class="grid gap-1.5"><span class="label">Row height (%)</span><Input type="number" min="30" max="250" step="5" placeholder="100" bind:value={p.fine.rowPct}/></label>
      <label class="grid gap-1.5"><span class="label">Room for a printed letterhead (mm)</span><Input type="number" min="0" max="120" step="1" placeholder="None" bind:value={p.fine.letterheadMm}/></label>
     {/if}
     <label class="grid gap-1.5"><span class="label">Signature height (mm)</span><Input type="number" min="6" max="50" step="1" placeholder="15" bind:value={p.fine.signMm}/></label>
     {#if general||pageParts[key as PrintPage]?.includes('upiQr')}<label class="grid gap-1.5"><span class="label">UPI QR code (mm)</span><Input type="number" min="12" max="70" step="1" placeholder="As its column" bind:value={p.fine.qrMm}/></label>{/if}
     <label class="grid gap-1.5"><span class="label">Your own colour</span><span class="flex items-center gap-2"><input type="color" class="h-9 w-12 cursor-pointer rounded border bg-white" aria-label="Your own colour" value={p.fine.colour||`#${printAccents[p.accent??''].rgb.map(n=>n.toString(16).padStart(2,'0')).join('')}`} onchange={e=>p.fine.colour=e.currentTarget.value}/>{#if p.fine.colour}<Button type="button" variant="ghost" size="sm" onclick={()=>{p.fine.colour='';queuePrint()}}>Use the colour above</Button>{/if}</span></label>
    </div>
    {#if p.fine.letterheadMm}<p class="label">The business’s name, details and logo are not printed: your paper has them at the top.</p>{/if}
    <div class="grid gap-4 sm:grid-cols-2">
     <div class="grid gap-1.5"><span class="label">Table lines</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={p.fine.lines??''} onValueChange={v=>{p.fine.lines=v as FinePrint['lines'];queuePrint()}} aria-label={`${key} table lines`}>{#each [['','Thin'],['bold','Bold'],['grid','Boxes'],['none','None']] as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
     <div class="grid content-start gap-2"><SettingToggle box checked={p.fine.stamp!=='hide'} onCheckedChange={on=>p.fine.stamp=on?'':'hide'}>“Generated on” line in the footer</SettingToggle><SettingToggle box checked={p.fine.pageNo!=='hide'} onCheckedChange={on=>p.fine.pageNo=on?'':'hide'}>Page numbers</SettingToggle></div>
    </div>
   </SettingsCard>
{/snippet}
{#snippet onlyAdmins(what:string)}<p class="label">Only the owner and administrators can change {what}.</p>{/snippet}
{#snippet head(heading:string,note?:string)}<div class="grid gap-1"><Card.Title class="font-semibold">{heading}</Card.Title>{#if note}<Card.Description class="text-xs">{note}</Card.Description>{/if}</div>{/snippet}
{#snippet top(heading:string,note:string)}<div class="grid gap-1 border-b pb-3 px-0.5"><h2 class="text-2xl font-semibold tracking-tight">{heading}</h2><p class="text-muted-foreground text-sm">{note}</p></div>{/snippet}
<!-- Where a section's autosave stands, under its cards: saving, saved, or what to fix. -->
{#snippet saveState(busy:boolean,error:string,saved:boolean,what:string)}
 {#if !canEdit}{@render onlyAdmins(what)}
 {:else if error}<p class="text-destructive" role="alert">{error}</p>
 {:else}<p class="label flex items-center gap-1.5" aria-live="polite">{#if busy}<Spinner class="size-4"/>Saving…{:else if saved}<Check class="size-4 text-green-700"/>Saved{:else}Changes save by themselves.{/if}</p>{/if}
{/snippet}
{#snippet settingsSave(what:string,on:string)}{@render saveState(setBusy,tab===on?setError:'',setSaved,what)}{/snippet}
{#snippet labelFields(use:LabelUse,heading:string,note:string)}{const s=$derived(labelSizes[use])}<SettingsCard class="sm:grid-cols-4">
 <div class="sm:col-span-4">{@render head(heading,note)}</div>
 <label class="grid gap-1.5 sm:col-span-4"><span class="label">Paper size</span><NativeSelect class="w-full" value={labelPresets.find(p=>p.w===s.w&&p.h===s.h)?.name??'custom'} onchange={e=>{const p=labelPresets.find(x=>x.name===e.currentTarget.value);if(p)setSize(use,{w:p.w,h:p.h,m:marginFor(p.w,p.h)})}}>{#each labelPresets as p}<option value={p.name}>{p.name}</option>{/each}<option value="custom">Custom size</option></NativeSelect></label>
 <label class="grid gap-1.5"><span class="label">Width (mm)</span><Input type="number" min="10" max="300" step="0.1" value={s.w} onchange={e=>{const w=Number(e.currentTarget.value);if(w>=10&&w<=300)setSize(use,{...s,w})}}/></label>
 <label class="grid gap-1.5"><span class="label">Height (mm)</span><Input type="number" min="10" max="300" step="0.1" value={s.h} onchange={e=>{const h=Number(e.currentTarget.value);if(h>=10&&h<=300)setSize(use,{...s,h})}}/></label>
 <label class="grid gap-1.5"><span class="label">Margin (mm)</span><Input type="number" min="0" max="20" step="0.5" value={s.m} onchange={e=>{const m=Number(e.currentTarget.value);if(m>=0&&m<=20)setSize(use,{...s,m})}}/></label>
 <div class="grid content-end"><Button variant="outline" onclick={()=>testLabel(use)}><Printer data-icon="inline-start"/>Print test label</Button></div>
</SettingsCard>{/snippet}
<!-- Wide screens: the sections are a menu on the left. Phones: /settings is the list of sections, each opening on its own page with
     "All settings" to go back; grid-cols-1 keeps a wide table inside its card instead of widening the page. The page takes the
     whole width beside the app's sidebar (App.svelte drops its max width and most of its margin here): with both sidebars open
     the old 64rem cap and wide gaps left the cards too narrow. -->
<!-- A section with a menu of its own (Printing's pages) narrows this menu to its icons, as the app's sidebar narrows on Settings
     (App.svelte): one menu at a time keeps its words, and the cards keep their room. -->
<Tabs.Root value={tab} onValueChange={open} class={cn('grid w-full grid-cols-1 items-start gap-4',narrow?'md:grid-cols-[3.25rem_minmax(0,1fr)] md:gap-3':'md:grid-cols-[11.5rem_minmax(0,1fr)] md:gap-4 xl:grid-cols-[13rem_minmax(0,1fr)] xl:gap-5')}>
 <Tabs.List {@attach slideMark} class={cn('mark-list mark-wide no-print flex h-auto w-full flex-col items-stretch justify-start gap-1 bg-transparent p-0 md:sticky md:top-[calc(var(--header-h)+1rem)]',chosen?'max-md:hidden':'max-md:gap-0 max-md:divide-y max-md:overflow-hidden max-md:rounded-lg max-md:border max-md:bg-white','[--mark-radius:0.75rem]')} aria-label="Settings">
  {#each tabs as [value,label,Icon] (value)}<Tabs.Trigger {value} title={narrow?label:undefined} onclick={()=>{if(!chosen&&value===tab)open(value)}} class={cn('flex h-auto w-full flex-none shrink-0 items-center justify-start gap-2 rounded-md px-3 py-2 text-left text-sm font-medium text-muted-foreground transition-colors hover:text-black data-[state=inactive]:hover:bg-muted max-md:gap-3 max-md:rounded-none max-md:px-4 max-md:py-3.5 max-md:text-[15px] max-md:text-black md:data-active:text-black',narrow&&'md:justify-center md:px-0')}><Icon class="size-4 shrink-0 max-md:size-5 max-md:text-muted-foreground"/><span class={cn(narrow&&'md:sr-only')}>{label}</span><ChevronRight class="text-muted-foreground ml-auto size-4 md:hidden"/></Tabs.Trigger>{/each}
 </Tabs.List>
 <div class={cn('grid min-w-0 gap-3',!chosen&&'max-md:hidden')}>
 <a href="/settings" class="no-print label flex items-center gap-1.5 justify-self-start py-1 text-sm hover:text-black md:hidden" aria-label={`All settings (now ${tabLabel})`}><ArrowLeft class="size-4"/>All settings</a>

 <Tabs.Content value="business" class="grid min-w-0 gap-4">{#if drawn.has('business')}
  {@render top('Business','Who the business is and the bank account it is paid into: printed on statements, bills and record printouts.')}
  <SettingsCard>
   {@render head('Business details',`Company ID: ${c.slug}`)}
   <form class="grid gap-4" bind:this={bizForm} onsubmit={e=>{e.preventDefault();queueBusiness()}} onchange={queueBusiness}>
    <fieldset class="grid gap-4 sm:grid-cols-2" disabled={!canEdit}>
     <label class="grid gap-1.5 sm:col-span-2"><span class="label">Business name</span><Input name="name" value={c.name} required minlength={2} maxlength={100} oninput={title}/></label>
     <label class="grid gap-1.5"><span class="label">Industry</span><NativeSelect class="w-full" name="industry" value={industry.key}>{#each industryChoices as i (i.key)}<option value={i.key}>{i.name}</option>{/each}</NativeSelect><span class="label text-xs">{precious?'Works in gold or silver: jewellery.':'Sets the usual GST, categories offered and what the menus show.'}</span></label>
     <label class="grid gap-1.5"><span class="label">Business type</span><NativeSelect class="w-full" name="businessType" value={c.businessType||'Retailer'}>{#each businessTypes as t}<option>{t}</option>{/each}</NativeSelect></label>
     <label class="grid gap-1.5"><span class="label">Business email</span><Input name="email" type="email" value={c.email} required maxlength={254}/></label>
     <label class="grid gap-1.5"><span class="label">Phone</span><Input name="phone" type="tel" value={c.phone} required pattern={patterns.phone}/></label>
     <label class="grid content-start gap-1.5"><span class="label">GSTIN (optional)</span><Input name="gstin" value={c.gstin} pattern={patterns.gstin} maxlength={15} oninput={upper}/>{#if c.gstin&&c.gstinVerified}<span class="flex items-center gap-1 text-xs text-emerald-800"><BadgeCheck class="size-3.5 shrink-0"/>Verified by AnnexOne. A new GSTIN has to be verified again.</span>{:else if c.gstin}<span class="label text-xs">Not verified: another business could type it too. Report a problem under Customer care to have it checked.</span>{/if}</label>
     <label class="grid content-start gap-1.5"><span class="label">PAN (optional)</span><Input name="pan" value={c.pan} pattern={patterns.pan} maxlength={10} oninput={upper}/></label>
     <label class="grid gap-1.5"><span class="label">PIN code</span><Input name="pincode" value={c.pincode} required pattern={patterns.pincode} inputmode="numeric" maxlength={6}/></label>
     <label class="grid gap-1.5 sm:col-span-2"><span class="label">Address</span><Input name="address" value={c.address} required minlength={5} maxlength={500}/></label>
     <label class="grid gap-1.5"><span class="label">City</span><Input name="city" value={c.city} required minlength={2} maxlength={80} oninput={title}/></label>
     <div class="grid gap-1.5"><span class="label">State</span><StatePicker name="state" bind:value={bizState} onchange={()=>queueBusiness()}/></div>
     <div class="grid gap-0.5 border-t pt-4 sm:col-span-2"><h4 class="font-medium">Bank account and UPI (optional)</h4><p class="label">Printed as Pay to on sales bills, retail bills, estimates and orders. With a UPI ID and “UPI QR code to pay what is due” ticked under Settings → Printing → Details to show, a bill also prints a QR code that pays its balance in any UPI app.</p></div>
     <label class="grid gap-1.5"><span class="label">Bank</span><Input name="bankName" value={c.bank?.name??''} maxlength={80} placeholder="State Bank of India"/></label>
     <label class="grid gap-1.5"><span class="label">Account name</span><Input name="bankHolder" value={c.bank?.holder??''} maxlength={100} placeholder={c.name}/></label>
     <label class="grid gap-1.5"><span class="label">Account number</span><Input name="bankAccount" value={c.bank?.account??''} inputmode="numeric" maxlength={24}/></label>
     <label class="grid gap-1.5"><span class="label">IFSC</span><Input name="bankIfsc" value={c.bank?.ifsc??''} maxlength={11} oninput={upper} placeholder="SBIN0001234"/></label>
     <label class="grid gap-1.5"><span class="label">Branch</span><Input name="bankBranch" value={c.bank?.branch??''} maxlength={80}/></label>
     <label class="grid gap-1.5"><span class="label">UPI ID</span><Input name="upi" value={c.upi??''} maxlength={130} autocapitalize="none" placeholder="shop@okaxis"/></label>
    </fieldset>
    {@render saveState(busy,error,bizSaved,'business details')}
   </form>
  </SettingsCard>
  <SettingsCard>
   {@render head('GST setup',`${industry.name}: how bills charge GST and what a new product starts with.${gstOwn?'':' The industry’s, until you change it.'}`)}
   <div class="grid gap-3" role="group" aria-label="GST setup" onchangecapture={()=>{if(!canEdit)return;gstOwn=true;queueSettings()}} onclickcapture={e=>{if(!canEdit||!(e.target as HTMLElement).closest('button'))return;gstOwn=true;queueSettings()}}>
    <fieldset class="contents" disabled={!canEdit}><GstSetupFields bind:gst {industry} gstin={c.gstin??''}/></fieldset>
    {#if taxFree(gst)}<p class="rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-sm text-amber-900">Sales, retail bills and estimates now save without tax{gst.scheme==='composition'?', printed as Bills of supply with the composition note':''}. Purchases keep their seller’s tax.</p>{/if}
    {@render saveState(setBusy,setError,setSaved,'GST setup')}
   </div>
  </SettingsCard>
  <SettingsCard>
   {@render head('Logo','Printed at the top left of every invoice, retail bill, estimate, order, payment, work entry and statement, beside the business name, whichever print page it is on; bills sent on AES carry it too. A logo on white or a transparent background looks best.')}
   {#if logoOf(c)}
    {#if logoNew}<p class="rounded-md border border-black bg-muted px-3 py-2 text-sm" role="status">Logo saved. Below is how it prints at the top of a bill: if it sits wrong, change its height, zoom or the part that shows, then save.</p>{/if}
    {#key logoOf(c)}<LogoFrame src={imageSrc(logoOf(c))} saved={c.logoFit} name={c.name} details={logoDetails} {canEdit} busy={logoBusy} {previewing} save={fit=>setLogo(logoOf(c),fit).then(()=>{if(!logoError)logoNew=false})} preview={previewLogo}/>{/key}
   {:else}<div class="grid h-24 w-48 place-items-center rounded-md border bg-white"><span class="label">No logo</span></div>{/if}
   {#if canEdit}<div class="flex flex-wrap items-center gap-2"><label class={cn('inline-flex cursor-pointer items-center gap-2 rounded-md border px-3 py-1.5 text-sm hover:bg-muted',logoBusy&&'pointer-events-none opacity-50')}><input type="file" accept="image/*" class="sr-only" disabled={logoBusy} onchange={uploadLogo}/>{logoOf(c)?'Change logo':'Upload logo'}</label>{#if logoOf(c)}<Button variant="ghost" disabled={logoBusy} onclick={()=>{logoNew=false;void setLogo('')}}>Remove</Button>{/if}{#if logoBusy}<span class="label flex items-center gap-1.5"><Spinner class="size-4"/>Saving…</span>{/if}</div>
   {#if logoError}<p class="text-destructive" role="alert">{logoError}</p>{/if}{:else}{@render onlyAdmins('the logo')}{/if}
  </SettingsCard>
  <SettingsCard>
   {@render head('Fine in metal stock','The company’s own metal, moved by metal stock entries and fine payments.')}
   <dl class="facts">{#each store.settings.metals as m (m.name)}<div><dt>{m.name}</dt><dd class="tabular-nums">{m.type==='imitation'?'No fine (imitation)':grams(metalStock(c,m.name))}</dd></div>{/each}</dl>
  </SettingsCard>
 {/if}</Tabs.Content>

 <Tabs.Content value="companies" class="grid min-w-0 gap-4">{#if drawn.has('companies')}
  {@render top('Companies',`Your account runs up to ${maxFirms} companies, each with its own GSTIN, business details, logo, settings, team and books. The company you registered opens with your account's password; any other opens with a password of its own, if you give it one below, and every company that is not private opens with the M-Pin it has on a device, set under Devices and safety.`)}
  <SettingsCard>
   {@render head('Your companies','Switch company from the top of the sidebar. Every switch asks for the M-Pin the company has on this device (the one you registered also takes your password); a company not on this device yet opens with your account’s password. Add a company to a device, and set or change its M-Pin, under Devices and safety while working in it: each device has only the companies you add to it.')}
   <ul class="grid gap-2">{#each store.firms as f (f.id)}<li class="grid gap-3 rounded-md border px-3 py-2">
    <div class="flex flex-wrap items-center gap-3"><Building class="text-muted-foreground size-5 shrink-0"/><div class="min-w-48 flex-1"><div class="truncate font-medium">{f.name}{f.main?' · registered first':''}</div><div class="label flex flex-wrap items-center gap-x-1.5">{#if f.private}<LockKeyhole class="size-3.5"/>Private · opens with {f.main?'your account’s':'its own'} password{:else if f.pin}<KeyRound class="size-3.5"/>M-Pin on this device{f.main?' · or your account’s password':f.password?' · or its own password':''}{:else if f.main}<LockKeyhole class="size-3.5"/>Opens with your account’s password{:else if f.password}<LockKeyhole class="size-3.5"/>Not on this device · opens with its own password{:else}<LockKeyholeOpen class="size-3.5"/>Not on this device · opens with your account’s password{/if}<span>· {[f.username?`@${f.username}`:'',f.gstin||'No GSTIN',f.city].filter(Boolean).join(' · ')}</span></div></div>
     {#if f.private}<span class="label inline-flex items-center gap-1" title="Off the company switch, no M-Pin: it opens with its own password">Private</span>{:else if !f.pin&&f.id===c.id}<Button size="sm" variant="ghost" href={`/settings?tab=devices&add=${encodeURIComponent(f.id)}`}><Plus data-icon="inline-start"/>Add to this device</Button>{/if}
     {#if f.id===c.id}<span class="label inline-flex items-center gap-1"><Check class="size-4"/>Working here</span>{:else}<Button size="sm" variant="outline" onclick={()=>switchTo(f.id)}><LockKeyhole data-icon="inline-start"/>Switch</Button>{/if}
     {#if !f.main&&f.id!==c.id&&firmDel.id!==f.id}<Button size="sm" variant="ghost" class="text-destructive hover:text-destructive" onclick={()=>openFirmDelete(f.id)}><Trash2 data-icon="inline-start"/>Delete</Button>{/if}</div>
    {#if firmDel.id===f.id}
     <form class="grid gap-3 rounded-md border border-destructive/40 bg-destructive/5 p-3" onsubmit={deleteFirmStep}>
      <p class="text-sm"><span class="font-semibold text-destructive">Delete {f.name} for good?</span> Its records, team, M-Pins, files and backups go with it, and it cannot be undone. {firmDel.sent?`Enter the 6-digit code we emailed to ${store.user?.email??'your email'}.`:'Enter your account’s password: we email you a code to confirm.'}</p>
      <fieldset class="grid gap-3 sm:grid-cols-2" disabled={firmDel.busy}>
       <label class="grid gap-1.5"><span class="label">Your password</span><Input type="password" bind:value={firmDel.password} required maxlength={72} autocomplete="current-password"/></label>
       {#if firmDel.sent}<label class="grid gap-1.5"><span class="label">Emailed code</span><Input bind:value={firmDel.code} required inputmode="numeric" pattern={"[0-9]{6}"} maxlength={6} autocomplete="one-time-code" placeholder="6 digits"/></label>{/if}
      </fieldset>
      {#if firmDel.error}<p class="text-destructive text-sm" role="alert">{firmDel.error}</p>{/if}
      <div class="flex flex-wrap gap-2"><Button type="submit" variant="destructive" size="sm" disabled={firmDel.busy}><Trash2 data-icon="inline-start"/>{firmDel.busy?'Working…':firmDel.sent?`Delete ${f.name}`:'Email me a code'}</Button><Button type="button" variant="ghost" size="sm" onclick={()=>openFirmDelete('')}>Cancel</Button></div>
     </form>
    {/if}
   </li>{/each}</ul>
  </SettingsCard>
  <CompanyPrivacy {store}/>
  <SettingsCard>
   {#if store.firms.length<maxFirms}
    {@render head('Register another company','It starts empty, working in the metal you choose, with its own unique username and password; we email a code to confirm. Switch to it with its own password, add it to this device with an M-Pin under Devices and safety, or sign in directly with its username or your email and its own password.')}
    <form class="grid gap-4" onsubmit={register}>
     <fieldset class="grid gap-4 sm:grid-cols-2" disabled={firmBusy}>
      <label class="grid gap-1.5"><span class="label">Company name</span><Input name="name" required minlength={2} maxlength={100} oninput={title} placeholder="Shreeji Silver"/></label>
      <label class="grid gap-1.5"><span class="label">Company username (unique · for login &amp; AES)</span><Input name="username" required pattern={patterns.username} minlength={3} maxlength={30} autocapitalize="none" autocomplete="username" placeholder="shreeji.silver" title="3–30 letters, numbers, dots, hyphens or underscores"/></label>
      <div class="grid gap-3 sm:col-span-2"><IndustryPicker bind:industry={firmIndustry} bind:worksIn={firmWorksIn} bind:countBy={firmCountBy} label="Company type: what kind of business"/></div>
      <label class="grid gap-1.5"><span class="label">Business type</span><NativeSelect class="w-full" name="businessType">{#each businessTypes as t}<option selected={t===c.businessType}>{t}</option>{/each}</NativeSelect></label>
      <label class="grid gap-1.5"><span class="label">Business email (yours, or one only this company uses)</span><Input name="email" type="email" required maxlength={254} value={store.user?.email??''}/></label>
      <label class="grid gap-1.5"><span class="label">Phone</span><Input name="phone" type="tel" required pattern={patterns.phone} value={c.phone??''}/></label>
      <label class="grid gap-1.5"><span class="label">GSTIN (optional, its own)</span><Input name="gstin" pattern={patterns.gstin} maxlength={15} oninput={upper} bind:value={firmGstin}/></label>
      <label class="grid gap-1.5"><span class="label">PAN (optional)</span><Input name="pan" pattern={patterns.pan} maxlength={10} oninput={upper}/></label>
      <label class="grid gap-1.5"><span class="label">PIN code</span><Input name="pincode" required pattern={patterns.pincode} inputmode="numeric" maxlength={6} value={c.pincode??''}/></label>
      <label class="grid gap-1.5 sm:col-span-2"><span class="label">Address</span><Input name="address" required minlength={5} maxlength={500} value={c.address??''}/></label>
      <label class="grid gap-1.5"><span class="label">City</span><Input name="city" required minlength={2} maxlength={80} oninput={title} value={c.city??''}/></label>
      <div class="grid gap-1.5"><span class="label">State</span><StatePicker name="state" bind:value={firmState}/></div>
      {#if firmInd}<div class="grid gap-2 rounded-lg border p-3 sm:col-span-2" role="group" aria-label="GST setup" onchangecapture={()=>firmGstTouched=true} onclickcapture={e=>{if((e.target as HTMLElement).closest('button'))firmGstTouched=true}}><span class="text-sm font-medium">GST setup</span><GstSetupFields bind:gst={firmGst} industry={firmInd} gstin={firmGstin}/></div>{/if}
      <label class="grid gap-1.5"><span class="label">Password of this company</span><Input name="password" type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
      <label class="grid gap-1.5"><span class="label">The same again</span><Input name="again" type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
      <p class="label sm:col-span-2">It cannot be your account’s password or another company’s: each company needs its own.</p>
      {#if firmCode.sent}<label class="grid gap-1.5 sm:col-span-2"><span class="label">6-digit code we emailed to {store.user?.email??'your email'}</span><Input bind:value={firmCode.code} required inputmode="numeric" pattern={"[0-9]{6}"} maxlength={6} autocomplete="one-time-code" placeholder="6 digits"/></label>{/if}
     </fieldset>
     {#if firmError}<p class="text-destructive" role="alert">{firmError}</p>{/if}
     <div class="flex flex-wrap items-center gap-2"><Button type="submit" class="max-sm:w-full" disabled={firmBusy}><Plus data-icon="inline-start"/>{firmBusy?(firmCode.sent?'Registering…':'Sending code…'):firmCode.sent?'Verify and register':'Register company'}</Button>
      {#if firmCode.sent}<Button type="button" variant="ghost" class="max-sm:w-full" disabled={firmBusy} onclick={resendFirmCode}>Change details or get a new code</Button>{/if}</div>
    </form>
   {:else}{@render head('Register another company',`Your account runs ${maxFirms} companies, the most it can.`)}{/if}
  </SettingsCard>
 {/if}</Tabs.Content>

 <Tabs.Content value="working" class="grid min-w-0 gap-4">{#if drawn.has('working')}
  {@render top('Metal and weights','How the business works, for everyone in it.')}
  <fieldset class="grid min-w-0 gap-4" disabled={!canEdit} onchange={queueSettings}>
   <SettingsCard>
    {@render head('Metals','Add precious metals, or imitation ones such as Brass. Each metal is kept apart: its own products, racks, bills, payments, customer balances and metal stock, and nothing of one metal shows in another; a new metal starts empty. An imitation metal has no purity: no fine, no stock per purity and no range groups; its stock and racks hold weight and pieces. Any metal, Gold and Silver too, can be removed while nothing holds it; one in use cannot be renamed, removed or change type. At least one metal stays.')}
    <div class="grid gap-2 xl:hidden">{#each metalRows as m,i (i)}{const used=$derived(inUse(m.name))}
     <div class="grid gap-3 rounded-md border p-3">
      <div class="flex items-center gap-2"><span class={['metal-dot',m.name.toLowerCase()]}></span>{#if builtIn(m)||used}<span class="font-medium">{m.name}</span>{:else}<Input class="min-w-0 flex-1" aria-label="Metal name" maxlength={30} bind:value={m.name} placeholder="Brass"/>{/if}<span class="label ml-auto shrink-0 tabular-nums">{m.type==='imitation'?'No fine':`Stock ${grams(metalStock(c,m.name))}`}</span></div>
      <div class="grid grid-cols-2 gap-2">
       <div class="grid gap-1"><span class="label">Type</span>{#if builtIn(m)}<span class="py-1.5">Precious</span>{:else if used}<span class="py-1.5 capitalize">{m.type}</span>{:else}<NativeSelect class="w-full" aria-label="Type" bind:value={m.type}><option value="precious">Precious</option><option value="imitation">Imitation</option></NativeSelect>{/if}</div>
       <label class="grid gap-1"><span class="label">{m.type==='imitation'?'Count by':'Show weights in'}</span>{@render unitPick(m)}</label>
       <label class="col-span-2 grid gap-1"><span class="label">Decimals (precision)</span><NativeSelect class="w-full" bind:value={m.decimals}>{#each [0,1,2,3] as n}<option value={n}>{n} · {sample(n)}</option>{/each}</NativeSelect></label>
      </div>
      {#if used}<span class="label" title="Products, racks, bills, payments, balances or metal stock hold it">In use: it cannot be renamed or removed</span>{:else}<Button type="button" size="sm" variant="outline" class="justify-self-start" disabled={metalRows.length<2} title={metalRows.length<2?'At least one metal stays':''} onclick={()=>{metalRows.splice(i,1);queueSettings()}}>Remove {m.name||'metal'}</Button>{/if}
     </div>
    {/each}</div>
    <div class="hidden overflow-x-auto rounded-md border px-2 xl:block"><Table.Root class="data-table w-full"><thead><tr><th>Name</th><th>Type</th><th>Decimals (precision)</th><th>Count by</th><th>Metal stock</th><th></th></tr></thead><tbody>
     {#each metalRows as m,i (i)}{const used=$derived(inUse(m.name))}<tr>
      <td><span class="flex items-center gap-1.5"><span class={['metal-dot',m.name.toLowerCase()]}></span>{#if builtIn(m)||used}<span class="font-medium">{m.name}</span>{:else}<Input class="min-w-32" aria-label="Metal name" maxlength={30} bind:value={m.name} placeholder="Brass"/>{/if}</span></td>
      <td>{#if builtIn(m)}Precious{:else if used}<span class="capitalize">{m.type}</span>{:else}<NativeSelect class="w-full min-w-28" aria-label="Type" bind:value={m.type}><option value="precious">Precious</option><option value="imitation">Imitation</option></NativeSelect>{/if}</td>
      <td><NativeSelect class="w-full" aria-label="Decimals" bind:value={m.decimals}>{#each [0,1,2,3] as n}<option value={n}>{n} · {sample(n)}</option>{/each}</NativeSelect></td>
      <td>{@render unitPick(m)}</td>
      <td class="num">{m.type==='imitation'?'—':grams(metalStock(c,m.name))}</td>
      <td>{#if used}<span class="label" title="Products, racks, bills, payments, balances or metal stock hold it">In use</span>{:else}<Button type="button" size="sm" variant="ghost" disabled={metalRows.length<2} title={metalRows.length<2?'At least one metal stays':''} onclick={()=>{metalRows.splice(i,1);queueSettings()}}>Remove</Button>{/if}</td>
     </tr>{/each}
    </tbody></Table.Root></div>
    <div class="flex flex-wrap gap-2"><Button type="button" variant="outline" onclick={()=>addMetal()}>Add metal</Button>{#each ['Gold','Silver'].filter(n=>!metalNames.includes(n)) as n (n)}<Button type="button" variant="outline" onclick={()=>{addMetal(n);queueSettings()}}>Add {n}</Button>{/each}{#if !metalNames.some(x=>x.toLowerCase()==='general')}<Button type="button" variant="outline" title="Any goods, with no purity or fine: bills take a weight or pieces" onclick={()=>{addMetal('General','imitation');queueSettings()}}>Add General</Button>{/if}<Button type="button" variant="outline" onclick={()=>{addImitation();queueSettings()}} disabled={imitationMetals.every(n=>metalNames.some(x=>x.toLowerCase()===n.toLowerCase()))}>Add imitation metals ({imitationMetals.join(', ')})</Button></div>
    <span class="label">Decimals and unit set how weights show on screen. Weights as weighed and stock keep every milligram.</span>
    <span class="label">Fine is kept to these decimals: each bill line and payment row rounds its fine, so bills, statements and balances add up to what they show. Changing them works out the fine of open bills and payments again from their weights, and balances follow; settled ones stay as they were.</span>
    {#if canEdit}{const fine=$derived(store.settings.metals.filter(m=>m.type!=='imitation'))}{#if fine.length}<div class="flex flex-wrap items-center gap-2"><span class="label">Bills and payments made before this kept fine to the milligram:</span>{#each fine as m (m.name)}<Button type="button" size="sm" variant="outline" disabled={rounding!==''} onclick={()=>roundFine(m.name)}>{rounding===m.name?'Rounding…':`Round open ${m.name} entries to ${m.decimals} decimal${m.decimals===1?'':'s'}`}</Button>{/each}</div>{/if}{/if}
   </SettingsCard>
   <SettingsCard>
    {@render head('Default profit rate and wastage','Statistics counts these as the profit of a bill line whose product is not among your products: net weight × profit wastage (fine; in money at a retail bill’s fine rate) plus net weight × profit rate. A product in your products counts its own purity, wastage and rates.')}
    <div class="grid gap-3">
     {#each metalRows as m,i (i)}
      <div class="grid items-end gap-3 rounded-md border p-3 sm:grid-cols-3">
       <div class="flex items-center gap-2 font-medium"><span class={['metal-dot',m.name.toLowerCase()]}></span>{m.name||'Metal'}</div>
       <RateInput label="Profit rate (₹)" min="0" places={2} placeholder="0" bind:value={()=>m.profitRatePaise?m.profitRatePaise/100:undefined,v=>{m.profitRatePaise=Math.max(0,Math.round((v||0)*100));queueSettings()}}/>
       {#if m.type!=='imitation'}<label class="grid gap-1"><span class="label">Profit wastage (%)</span><Input type="number" min="0" max="100" step="0.01" placeholder="0" value={m.profitWastageBps?m.profitWastageBps/100:''} oninput={e=>{m.profitWastageBps=Math.min(10000,Math.max(0,Math.round((Number(e.currentTarget.value)||0)*100)));queueSettings()}}/></label>{/if}
      </div>
     {/each}
    </div>
   </SettingsCard>
   <SettingsCard>
    {@render head('The metal switch',mode==='both'?'The metal switch in the header changes the metal for that browser tab.':`The app always works in ${mode.toLowerCase()}, without the metal switch.`)}
    <div class="grid gap-1.5"><span class="label">The business works in</span>
     <ToggleGroup.Root type="single" variant="outline" size="sm" value={mode} onValueChange={v=>{if(v){mode=v;queueSettings()}}} aria-label="The business works in">{#each [['both','All these metals'],...metalNames.map(n=>[n,`${n} only`])] as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
    </div>
    {#if mode==='both'}<div class="grid gap-1.5"><span class="label">The app opens in</span>
     <ToggleGroup.Root type="single" variant="outline" size="sm" value={opensIn} onValueChange={v=>{if(v){opensIn=v;queueSettings()}}} aria-label="The app opens in">{#each metalNames as m (m)}<ToggleGroup.Item value={m}><span class={['metal-dot',m.toLowerCase()]}></span>{m}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
    </div>{/if}
   </SettingsCard>
   <SettingsCard>
    {@render head('Product categories','Your own list, for products, bulk edits and shopping links. A category typed on a product joins it by itself.')}
    <Categories {store} {canEdit}/>
   </SettingsCard>
   <SettingsCard>
    {@render head('Retail bills','Each retail bill chooses With tax or Without tax; a new one starts with this.')}
    <ToggleGroup.Root type="single" variant="outline" size="sm" value={String(retailNoTax)} onValueChange={v=>{if(!v)return;retailNoTax=v==='true';queueSettings()}} aria-label="New retail bills start">{#each [['false','With tax'],['true','Without tax']] as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
   </SettingsCard>
   <SettingsCard>
    {@render head('Employee cost estimator','A new cost estimate of an employee (Cost marginer → Employees) starts with this working month and day; each estimate can change its own.')}
    <div class="grid gap-3 sm:grid-cols-3">
     <label class="grid gap-1.5"><span class="label">Working days a month</span><Input type="number" min="1" max="31" step="1" bind:value={workDays} placeholder="26"/></label>
     <label class="grid gap-1.5"><span class="label">Working hours a day</span><Input type="number" min="0.5" max="24" step="0.25" bind:value={workHours} placeholder="8"/></label>
     <div class="grid content-end"><Button variant="outline" href="/marginer?for=employees">Open the estimator</Button></div>
    </div>
   </SettingsCard>
  </fieldset>
  {@render settingsSave('these settings','working')}
 {/if}</Tabs.Content>

 <Tabs.Content value="notifications" class="grid min-w-0 gap-4">{#if drawn.has('notifications')}
  {@render top('Notifications','Emails the business gets by itself.')}
  <SettingsCard>
   {@render head('Low stock and low racks','Emails go out as soon as a sale, stock adjustment or rack change leaves a product at or under its minimum stock, a range group at or under its own, or a rack at or under its low weight. Each one is emailed once each time it goes low.')}
   <fieldset class="grid gap-4" disabled={!canEdit} onchange={queueSettings}>
    <SettingToggle bind:checked={lowMail}>Email when stock or a rack is low</SettingToggle>
    <label class="grid gap-1.5"><span class="label">Send to (up to 5, separated by commas; blank sends to the business email{c.email?`, ${c.email}`:''})</span><Input type="text" inputmode="email" maxlength={1300} disabled={!lowMail} bind:value={mailTo} placeholder={c.email||'owner@example.com'}/></label>
   </fieldset>
  </SettingsCard>
  <SettingsCard>
   {@render head('Customer dues','A customer’s dues in a metal are its bills less its payments, amount and fine apart, as its balance shows them. When a customer still owes at least the amount and the fine below, and its last payment in that metal is more than the days below old (with no payment yet, its first bill), a notification names the customer, what is owed and since when. It comes again every that many days while the dues stay. Customers are looked at once a day, from 9 in the morning.')}
   <fieldset class="grid gap-4" disabled={!canEdit} onchange={queueSettings}>
    <SettingToggle bind:checked={dueOn}>Notify me of customers who owe and have not paid or bought for a while</SettingToggle>
    <div class="grid gap-3 sm:grid-cols-3">
     <label class="grid gap-1.5"><span class="label">No bill or payment for more than (days)</span><Input type="number" min="1" max="3650" step="1" disabled={!dueOn} bind:value={dueDays} placeholder="30"/></label>
     <label class="grid gap-1.5"><span class="label">Owing at least (₹), blank for any</span><Input type="number" min="0" step="0.01" inputmode="decimal" disabled={!dueOn} bind:value={dueRupees} placeholder="0"/></label>
     <label class="grid gap-1.5"><span class="label">And fine at least (g), blank for any</span><Input type="number" min="0" step="0.001" inputmode="decimal" disabled={!dueOn} bind:value={dueGrams} placeholder="0"/></label>
    </div>
    <SettingToggle bind:checked={dueMail} disabled={!dueOn}>Email it too, to the addresses above</SettingToggle>
    {#if dueOn}<p class="rounded-md bg-muted px-3 py-2">A customer owing {dueRupees?`₹${dueRupees.toLocaleString('en-IN')} or more`:'any amount'}{dueGrams?` and ${dueGrams} g fine or more`:''}, with nothing billed or paid for over {dueDays||30} days, is notified. The customer’s page shows the same check.</p>{/if}
   </fieldset>
  </SettingsCard>
  {@render settingsSave('notifications','notifications')}
 {/if}</Tabs.Content>

 <Tabs.Content value="aes" class="grid min-w-0 gap-4">{#if drawn.has('aes')}
  {@render top('Annex Ecosystem','Invoices between businesses on AnnexOne.')}
  <SettingsCard>
   {@render head('Sending and receiving invoices','An invoice you save for a customer who is on AnnexOne reaches them under AES invoices with a notification and an email to the addresses under Notifications. A customer with a username, or added with Find, gets theirs at once. A customer who only has a GSTIN gets theirs after you confirm the business under AES invoices, because a GSTIN is not proved. Invoices others made for you show there too, also those made before you joined, the same way.')}
   <fieldset class="grid gap-4" disabled={!canEdit} onchange={queueSettings}>
    <SettingToggle bind:checked={aesSend}>Send my invoices to customers on AnnexOne</SettingToggle>
    <SettingToggle bind:checked={aesReceive}>Receive invoices from businesses on AnnexOne</SettingToggle>
    <span class="label">Turning one off stops new invoices, and those you edit while it is off are taken back; the rest stay. With receiving off, other businesses cannot find you by username or GSTIN.</span>
   </fieldset>
  </SettingsCard>
  <SettingsCard>
   {@render head('Accepting invoices you receive','An invoice another business sends you waits under AES invoices until someone here accepts it. Accepted, it can be taken back only when both businesses agree: one asks, the other approves.')}
   <fieldset class="grid gap-3" disabled={!canEdit} onchange={queueSettings}>
    <ToggleGroup.Root type="single" variant="outline" size="sm" value={aesAccept} onValueChange={v=>{aesAccept=v as typeof aesAccept;queueSettings()}} aria-label="Accept received invoices">{#each [['','With a click'],['sign','With a signature']] as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
    <span class="label">{aesAccept==='sign'?'Accepting asks for a signature: the person’s own saved one (Your account), or one drawn on the pad there and then, which is kept with the invoice.':'Accepting takes one click, and who accepted and when are kept with the invoice.'}</span>
   </fieldset>
  </SettingsCard>
  <SettingsCard>
   {@render head('How others find you')}
   {const activeUsername=$derived(c.username||store.user?.username)}
   <p class="rounded-md bg-muted px-3 py-2">Others find you by {activeUsername?`the username ${activeUsername}`:'a username'}{c.gstin?` or the GSTIN ${c.gstin}`:''}.{activeUsername?'':' Set yours under Your account.'}</p>
  </SettingsCard>
  {@render settingsSave('these settings','aes')}
 {/if}</Tabs.Content>

 <Tabs.Content value="racks" class="grid min-w-0 gap-4">{#if drawn.has('racks')}
  {@render top('Racks','How racks warn and tidy themselves.')}
  <fieldset class="grid min-w-0 gap-4" disabled={!canEdit} onchange={queueSettings}>
   <SettingsCard>
    {@render head('Low rack alert','When a rack’s weight falls to this weight or less, the app asks whether to fill the rack or remove it. Low racks show at the top of every page and first in the rack list, and an email goes to the addresses under Notifications.')}
    <label class="grid max-w-56 gap-1.5"><span class="label">Default low weight ({rackUnit}), blank for no alert</span><Input type="number" min="0" step={unitStep(rackUnit)} bind:value={rackLow} placeholder={rackUnit==='kg'?'0.5':'500'}/></label>
    <span class="label">A rack with its own low weight, set on its form, uses that one instead.</span>
   </SettingsCard>
   <SettingsCard>
    {@render head('Nearest purity range (refills)','When a rack is low, AnnexOne suggests refilling it from a temporary rack holding the same product at the same purity, or at one within this range. When none is, it offers the same product at any purity.')}
    <label class="grid max-w-56 gap-1.5"><span class="label">Nearest purity range (± %)</span><Input type="number" min="0.01" max="50" step="0.1" bind:value={refillRange} placeholder="3"/></label>
    {const rfVal=$derived(refillRange&&refillRange>0&&refillRange<=50?refillRange:3)}
    <p class="rounded-md bg-muted px-3 py-2">Example: for 55% purity with range {rfVal}, looks for temporary rack stock between {(Math.max(0,55-rfVal)).toFixed(2).replace(/\.?0+$/,'')}% and {(Math.min(100,55+rfVal)).toFixed(2).replace(/\.?0+$/,'')}% ({(Math.max(0,55-rfVal)).toFixed(2).replace(/\.?0+$/,'')} &le; 55 &le; {(Math.min(100,55+rfVal)).toFixed(2).replace(/\.?0+$/,'')}). Default is 3%.</p>
   </SettingsCard>
   <SettingsCard>
    {@render head('Rack auto-remove','Takes small lines nobody uses off the racks. Only the rack changes: the product keeps its stock, and you can place the weight on a rack again.')}
    <SettingToggle bind:checked={rackClear}>Remove small, unused lines from racks automatically</SettingToggle>
    <label class="grid max-w-56 gap-1.5"><span class="label">Weight of the rack line: at or under ({rackUnit})</span><Input type="number" min={unitStep(rackUnit)} step={unitStep(rackUnit)} disabled={!rackClear} bind:value={rackGrams} placeholder={rackUnit==='kg'?'0.3':'300'}/></label>
    <div class="grid gap-1.5"><span class="label">Not used for</span>
     <div class="flex flex-wrap items-center gap-2"><ToggleGroup.Root type="single" variant="outline" size="sm" value={rackTime} disabled={!rackClear} onValueChange={v=>{if(v){rackTime=v as typeof rackTime;queueSettings()}}} aria-label="Not used for">{#each rackTimes as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>{#if rackTime==='days'}<Input class="w-24" type="number" min="1" max="3650" step="1" aria-label="Number of days" disabled={!rackClear} bind:value={rackDays}/>{/if}</div>
    </div>
    {#if rackClear}<p class="rounded-md bg-muted px-3 py-2">A rack line of {rackGrams?grams(fromUnit(rackGrams,rackUnit)):'the weight above'} or less comes off its rack when its weight has not changed and no issued bill has that product at that purity for {rackWait}.</p>{/if}
    <span class="label">A change applies at once when it saves, then it is checked every hour. Each removal is in the activity log.</span>
   </SettingsCard>
   <SettingsCard>
    {@render head('Product auto-remove','Takes small stock lines nobody uses off products, as rack auto-remove does for racks. The weight leaves the product’s stock and any rack holding it; each removal shows in the product’s History.')}
    <SettingToggle bind:checked={prodClear}>Remove small, unused stock lines from products automatically</SettingToggle>
    <label class="grid max-w-56 gap-1.5"><span class="label">Weight of the stock line: at or under ({rackUnit})</span><Input type="number" min={unitStep(rackUnit)} step={unitStep(rackUnit)} disabled={!prodClear} bind:value={prodGrams} placeholder={rackUnit==='kg'?'0.05':'50'}/></label>
    <div class="grid gap-1.5"><span class="label">Not used for</span>
     <div class="flex flex-wrap items-center gap-2"><ToggleGroup.Root type="single" variant="outline" size="sm" value={prodTime} disabled={!prodClear} onValueChange={v=>{if(v){prodTime=v;queueSettings()}}} aria-label="Product stock not used for">{#each rackTimes as [value,label] (value)}<ToggleGroup.Item {value}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>{#if prodTime==='days'}<Input class="w-24" type="number" min="1" max="3650" step="1" aria-label="Number of days" disabled={!prodClear} bind:value={prodDays}/>{/if}</div>
    </div>
    {#if prodClear}<p class="rounded-md bg-muted px-3 py-2">A product’s stock line of {prodGrams?grams(fromUnit(prodGrams,rackUnit)):'the weight above'} or less (or the product’s own weight, set on its form) comes off when no stock came onto it and no issued bill sold it at that purity for {prodWait}.</p>{/if}
    <span class="label">A change applies at once when it saves, then it is checked every hour.</span>
   </SettingsCard>
  </fieldset>
  {@render settingsSave('rack settings','racks')}
 {/if}</Tabs.Content>

 <Tabs.Content value="printing" class="grid min-w-0 gap-4">{#if drawn.has('printing')}
  {@render top('Printing','Each kind of printout has its page here. General is what every page follows until it is given its own settings: paper, copies, colour, what shows, signature, terms and footer; each page lists only the details it prints. The logo is under Business. On any page, Instant Print can print with a layout AnnexOne Desktop made for it, on its own computer and printer. Changes save by themselves, for everyone in the business.')}
  <!-- What prints and what is saved or sent as a PDF, each with every setting below. -->
  <SettingsCard>
   <div class="flex flex-wrap items-center justify-between gap-3">
    <ToggleGroup.Root type="single" variant="outline" value={way} onValueChange={v=>{if(v)openPage(printPage,v as 'print'|'pdf')}} aria-label="Settings for">{#each [['print','Printouts'],['pdf','PDF files']] as [value,label] (value)}<ToggleGroup.Item {value} class="px-4">{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
    <p class="label min-w-0 flex-1 basis-64">{way==='pdf'?'PDFs you download, email or send. They look like the printouts until they are given their own settings.':'What Print and Instant Print put on paper.'}</p>
   </div>
   {#if way==='pdf'}<fieldset disabled={!canEdit}><ToggleGroup.Root type="single" variant="outline" size="sm" value={String(!!ps.pdf.own)} onValueChange={v=>{if(v)setPdfOwn(v==='true')}} aria-label="PDF files: settings">{#each [['false','Same as printouts'],['true','Their own settings']] as [on,label] (on)}<ToggleGroup.Item value={on}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></fieldset>{/if}
  </SettingsCard>
  {#if way==='print'||ps.pdf.own}
  <div class="grid min-w-0 items-start gap-4 lg:grid-cols-[13rem_minmax(0,1fr)]">
   <nav {@attach slideMark} class="mark-list no-scrollbar relative flex min-w-0 gap-1 overflow-x-auto rounded-lg border bg-white p-1 lg:sticky lg:top-4 lg:flex-col lg:overflow-visible" aria-label="Print pages">
    {#each pagesShown as [key,label,note] (key)}{const own=$derived(key!=='general'&&!!(pset.pages[key as PrintPage]?.own||pset.pages[key as PrintPage]?.layoutId))}<button type="button" class={['flex shrink-0 items-center gap-2 rounded-md px-3 py-2 text-left text-sm font-medium whitespace-nowrap transition-colors',printPage===key?'text-black':'text-muted-foreground hover:bg-muted hover:text-black']} aria-current={printPage===key?'page':undefined} title={note} onclick={()=>openPage(key)}>{#if key==='general'}<Printer class="size-4"/>{/if}{label}{#if own}<span class={['ml-auto size-1.5 shrink-0 rounded-full bg-primary']} title="Has its own settings"></span>{/if}</button>{/each}
   </nav>
   <div class="grid min-w-0 gap-4">
    {#if printPage==='general'}
     <fieldset class="grid min-w-0 gap-4" disabled={!canEdit} onchange={queuePrint}>{@render look(pset,'general',true)}
      <!-- Every barcode and QR code the business prints or shows (lib/codes.ts), drawn as shapes so they print sharp. -->
      <SettingsCard>
       {@render head('Barcodes and QR codes','How every barcode and QR code prints and shows: labels, bills, PDFs, downloads and the screen. A label layout made in AnnexOne Desktop can give a code its own type, colour and edge.')}
       <div class="flex flex-wrap items-end gap-6"><img src={qrUrl('PRD-0007',pset.codes)} alt="Sample QR code" class="size-28 rounded border bg-white"/><div class="h-24 w-64 rounded border bg-white p-1 [&_svg]:size-full" aria-label="Sample barcode">{@html barSample}</div></div>
       <div class="grid gap-4 sm:grid-cols-2">
        {#each codeChoices as [k,label,opts] (k)}<div class={['grid gap-1.5',k==='barFormat'||k==='qrLevel'?'sm:col-span-2':'']}><span class="label">{label}</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={pset.codes[k]??codeDefaults[k]} onValueChange={v=>{if(!v)return;(pset.codes as Record<string,string>)[k]=v;queuePrint()}} aria-label={label}>{#each opts as [value,text] (value)}<ToggleGroup.Item {value}>{text}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>{/each}
        <label class="flex items-center gap-2"><input type="color" class="h-9 w-12 cursor-pointer rounded border bg-white" value={pset.codes.dark||codeDefaults.dark} onchange={e=>pset.codes.dark=e.currentTarget.value}/><span class="label">Code colour (dark enough to scan)</span></label>
        <label class="flex items-center gap-2"><input type="color" class="h-9 w-12 cursor-pointer rounded border bg-white" value={pset.codes.light||codeDefaults.light} onchange={e=>pset.codes.light=e.currentTarget.value}/><span class="label">Background</span></label>
       </div>
       <Button type="button" variant="ghost" size="sm" class="justify-self-start" onclick={()=>{pset.codes={};queuePrint()}}>Back to AnnexOne’s look</Button>
      </SettingsCard>
     </fieldset>
     {#if way==='print'}
     <!-- The two print shortcuts are this computer's own (lib/printkeys.svelte.ts), so they sit outside the business's settings. -->
     <SettingsCard>
      {@render head('Print shortcuts (this computer)','Two keys on every page that prints: Print opens the print window for the document itself, and Direct print sends it straight to its printer through AnnexOne Desktop, with no window. Click one, then press the keys you want.')}
      <div class="grid gap-3 sm:grid-cols-2" onkeydowncapture={takeKey}>
       {#each [['print','Print (with the print window)'],['direct','Direct print (straight to the printer)']] as [k,label] (k)}{const which=$derived(k as 'print'|'direct')}
        <div class="grid gap-1.5"><span class="label">{label}</span><Button type="button" variant={keyFor===which?'default':'outline'} class="justify-start font-mono" onclick={()=>keyFor=keyFor===which?'':which} onblur={()=>{if(keyFor===which)keyFor=''}}>{keyFor===which?'Press the keys… (Esc to stop)':printKeys[which]}</Button></div>
       {/each}
      </div>
      {#if printKeys.print!==printKeyDefaults.print||printKeys.direct!==printKeyDefaults.direct}<Button type="button" variant="ghost" size="sm" class="justify-self-start" onclick={()=>{setPrintKey('print',printKeyDefaults.print);setPrintKey('direct',printKeyDefaults.direct)}}>Back to Ctrl+P and Ctrl+Shift+P</Button>{/if}
     </SettingsCard>
     {/if}
     <div class="flex flex-wrap gap-2"><Button variant="outline" class="max-sm:w-full" onclick={()=>preview('general')} disabled={previewing}><Eye data-icon="inline-start"/>{previewing?'Making the preview…':'Preview a sample invoice'}</Button></div>
    {:else}{const meta=$derived(printPages.find(x=>x.key===printPage)!)}{const pg=$derived(pset.pages[meta.key])}{const kind=$derived(way==='pdf'?'':printerKind(meta.key))}{const paper=$derived(meta.onLabel||kind==='label'?'label':kind==='receipt'?'roll':'')}{const api=$derived(apiOf(pg,meta.key))}{const choices=$derived([...layouts].filter(l=>!l.hidden&&(!paper||l.paper===paper)&&(api?l.type===api:!l.type.startsWith('api:')||l.id===pg.layoutId)).sort((a,b)=>Number(a.type!==meta.layout)-Number(b.type!==meta.layout)||Number(!!a.preset)-Number(!!b.preset)))}
     <fieldset class="grid min-w-0 gap-4" disabled={!canEdit} onchange={queuePrint}>
      {#if meta.onLabel}
       <!-- A label page prints labels, never a sheet: no paper, orientation or text size, only the label's size. -->
       <SettingsCard>
        {@render head(meta.label,`${meta.note}. Labels print one a label on the label printer, never on a sheet, so this page has no page size, orientation, copies on one page or text size.`)}
       </SettingsCard>
       {@render labelFields(meta.key==='racks'?'rack':'product','Label size (Print label)','The size Print label prints at in this browser, saved for this computer and its label printer (also under Label printing).')}
      {:else}
      <SettingsCard>
       {@render head(meta.label,`${meta.note}.`)}
       <ToggleGroup.Root type="single" variant="outline" size="sm" value={String(!!pg.own)} onValueChange={v=>{if(!v)return;setOwn(meta.key,v==='true');queuePrint()}} aria-label={`${meta.label}: settings`}>{#each [['false','Follow General'],['true','Its own settings']] as [on,label] (on)}<ToggleGroup.Item value={on}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
       <p class="label">{pg.own?'This page prints with the settings below, whatever General says. They started as a copy of General.':meta.statement?'This page follows General’s details, colour and signature, on the statements’ sheet set under General.':'This page follows General. Give it its own settings to change its paper, copies, colour, what shows, signature, terms or footer alone. The logo is the business’s own, under Business.'}</p>
       {#if !pg.own&&(kind==='label'||kind==='receipt')}<p class="label text-amber-700">Its printer is a {kind} printer: General’s sheet does not fit it, so Instant Print needs a {kind} layout below.</p>{/if}
      </SettingsCard>
      {#if pg.own}{@render look(pg,meta.key,false,kind)}{/if}
      {/if}
      {#if way==='print'}<SettingsCard>
       {@render head('Instant Print','How this page prints at once on AnnexOne Desktop. Print always uses the design above. A label API fills a layout with your own choice of data.')}
       {#if hasFeature('printing')}
        <div class="grid gap-4 sm:grid-cols-2">
         {#if apisFor(meta.key).length}<label class="grid gap-1.5 sm:col-span-2"><span class="label">Label API</span><NativeSelect class="w-full" value={apiOf(pg,meta.key)} onchange={e=>{const v=e.currentTarget.value;apiPick[meta.key]=v;if((layoutType(pg.layoutId).startsWith('api:')?layoutType(pg.layoutId):'')!==v)pg.layoutId=v?layouts.find(l=>l.type===v&&!l.hidden&&(!paper||l.paper===paper))?.id??'':''}}><option value="">None: AnnexOne’s own data</option>{#each apisFor(meta.key) as x (x.slug)}<option value={`api:${x.slug}`}>{x.name}</option>{/each}</NativeSelect>
          <span class="label">Attach one of your label APIs and the page prints with a layout made on it, filled with the fields you chose. <a class="underline underline-offset-2" href="/apis">Label APIs</a></span></label>
         {:else if canWrite(store.user?.role??'','printing')}<p class="label sm:col-span-2">To print this page with your own choice of data, make a label API for it under <a class="underline underline-offset-2" href="/apis">Label APIs</a>; it can be attached here.</p>{/if}
         <label class="grid gap-1.5 sm:col-span-2"><span class="label">Layout</span><NativeSelect class="w-full" bind:value={pg.layoutId}><option value="">{meta.key==='products'?'AnnexOne’s QR label, or your layout for products (Instant print barcode always prints AnnexOne’s barcode label)':meta.onLabel?'AnnexOne’s rack label':'The design above (its PDF)'}</option>{#each choices as l (l.id)}<option value={l.id}>{l.name}{l.type&&l.type!==meta.layout?` · ${l.type}`:''}{l.widthMm?` · ${l.widthMm} × ${l.heightMm||'auto'} mm`:''}</option>{/each}{#if pg.layoutId&&!choices.some(l=>l.id===pg.layoutId)}<option value={pg.layoutId}>{layoutsLoaded?'A layout no longer there':'Loading…'}</option>{/if}</NativeSelect>
          <span class="label">{choices.length?`${choices.length} ${paper==='label'?'label ':paper==='roll'?'receipt ':''}layout${choices.length===1?'':'s'} available. A layout chosen here prints with this page’s figures${meta.onLabel?'':' in place of the PDF'}.`:`No ${paper==='label'?'label ':paper==='roll'?'receipt ':''}layouts ${api?'on this label API ':''}yet. Make one in AnnexOne Desktop (Layouts${api?' → Label APIs':''}); it shows here at once.`}</span></label>
         {#if desktop}<Button type="button" variant="outline" size="sm" class="justify-self-start sm:col-span-2" onclick={()=>desktop?.settings('layouts')}><Printer data-icon="inline-start"/>Open AnnexOne Desktop layouts</Button>{/if}
         <label class="grid gap-1.5"><span class="label">Computer</span><NativeSelect class="w-full" bind:value={pg.deviceId} onchange={()=>pg.printer=''}><option value="">As Printing &amp; I/O Devices says</option>{#each printing.devices.filter(d=>d.connected||d.id===pg.deviceId) as d (d.id)}<option value={d.id}>{d.name}{d.online?'':' (offline)'}</option>{/each}</NativeSelect></label>
         <label class="grid gap-1.5"><span class="label">Printer</span><NativeSelect class="w-full" bind:value={pg.printer} disabled={!pg.deviceId}><option value="">{pg.deviceId?'Its default printer':'As Printing & I/O Devices says'}</option>{#each printing.devices.find(d=>d.id===pg.deviceId)?.printers??[] as x (x.name)}<option value={x.name}>{x.name}{x.isDefault?' (default)':''}</option>{/each}</NativeSelect></label>
         <label class="grid gap-1.5"><span class="label">Prints each time (1–99){meta.statement?'; the Instant Print window starts with it':''}</span><Input type="number" min="1" max="99" step="1" placeholder="1" bind:value={pg.prints}/></label>
        </div>
       {:else}<p class="label">AnnexOne Desktop is not in your plan: Print uses the design above.</p>{/if}
      </SettingsCard>{/if}
     </fieldset>
     {#if ['invoice-tax','invoice','retail','delivery','estimates','orders','payments','statement','employee'].includes(meta.key)}<div class="flex flex-wrap gap-2"><Button variant="outline" class="max-sm:w-full" onclick={()=>preview(meta.key)} disabled={previewing}><Eye data-icon="inline-start"/>{previewing?'Making the preview…':`Preview a sample ${meta.label.toLowerCase()}`}</Button></div>{/if}
    {/if}
   </div>
  </div>
  {/if}
  {@render saveState(printBusy,printError,printSaved,'print settings')}
 {/if}</Tabs.Content>

 {#if hasFeature('printing')}
 <Tabs.Content value="io" class="grid min-w-0 gap-4">{#if drawn.has('io')}
  {@render top('Printing & I/O Devices','The computers running AnnexOne Desktop beside your printers, where Instant Print sends each kind of document, and the weighing scales and scanners on those computers’ COM ports.')}
  <PrintRoutesCard {store} {canEdit} />
  <PrintingDevices {store} {canEdit} />
 {/if}</Tabs.Content>
 {/if}

 <Tabs.Content value="labels" class="grid min-w-0 gap-4">{#if drawn.has('labels')}
  {@render top('Label printing','Labels print one per page at these sizes, saved for this computer and its label printer.')}
  {@render labelFields('rack','Rack labels','From 90 × 130 mm up, the label also lists what is on the rack. Smaller labels hold the QR code and the rack name side by side, or one above the other on a tall label, with the name as large as it fits.')}
  {@render labelFields('product','Product labels','The QR code, product name, code, metal and stock.')}
  {@render labelFields('slip','Pay slip labels','Work pay slips printed on the label printer (Works → Pay slips), one employee a label. A slip with many works prints smaller, and if it still does not fit, its works added up by template.')}
 {/if}</Tabs.Content>

 <Tabs.Content value="account" class="grid min-w-0 gap-4">{#if drawn.has('account')}
  {#if store.user}
   {@render top('Your account','Your own sign-in, for every company of the account.')}
   <SettingsCard>
    {@render head('Signed in as')}
    <dl class="facts"><div><dt>Name</dt><dd translate="no">{store.user.name}</dd></div><div><dt>Email</dt><dd translate="no">{store.user.email}</dd></div><div><dt>Role</dt><dd class="capitalize">{roleLabel(store.user.role)}</dd></div><div><dt>Username</dt><dd>{store.user.username||'Not set yet'}</dd></div></dl>
    <Button variant="outline" class="justify-self-start" onclick={logout}><LogOut data-icon="inline-start"/>Log out</Button>
   </SettingsCard>
   <!-- The person's own signature: accepting an AES invoice with a signature uses it (AesAccept). -->
   <SettingsCard>
    {@render head('Your signature','Used when you accept an invoice on AES with a signature. Draw it once; you can always draw a new one there.')}
    {#if store.user.signature&&!mySignPad}<div class="flex flex-wrap items-center gap-3"><img src={imageSrc(store.user.signature)} alt="Your signature" class="h-16 rounded border bg-white object-contain p-1"/><Button variant="outline" size="sm" onclick={()=>mySignPad=true}>Draw a new one</Button><Button variant="ghost" size="sm" onclick={()=>store.saveSignature('').then(r=>toast.success(r.message)).catch(e=>toast.error((e as Error).message))}>Remove</Button></div>
    {:else if mySignPad}<SignaturePad save={async f=>{const id=await store.addImage(f,'signatures');toast.success((await store.saveSignature(id)).message);mySignPad=false}} cancel={()=>mySignPad=false}/>
    {:else}<Button variant="outline" class="justify-self-start" onclick={()=>mySignPad=true}>Draw your signature</Button>{/if}
   </SettingsCard>
   <!-- The language of the app on this device (lib/i18n.svelte.ts); printed bills, statements and PDFs stay in English. -->
   <SettingsCard>
    {@render head('Language','The app on this device in English, Hindi or Gujarati. Printed bills, statements and PDFs stay in English.')}
    <LanguageSwitch variant="buttons"/>
   </SettingsCard>
   <!-- Night mode on this device (lib/theme.svelte.ts); printed bills and PDFs stay black on white. -->
   <SettingsCard>
    {@render head('Night mode','A dark screen for evenings and low light, on this device. Printed bills, labels and PDFs stay black on white.')}
    <ThemeSwitch variant="buttons"/>
   </SettingsCard>
   <!-- The account's plan, given by AnnexOne (root console); every company of the account and its whole team share it. -->
   {#if store.access}{const x=$derived(store.access)}<SettingsCard>
    {@render head('Your plan',x.source==='root'?'The root account has every feature.':'Every company of your account and its whole team share it.')}
    <dl class="facts"><div><dt>Plan</dt><dd>{x.plan}</dd></div><div><dt>Runs</dt><dd>{x.endsAt?accessLabel(x).split(' · ').at(-1):'With no end'}</dd></div><div><dt>Charge</dt><dd>{x.free?'Free of charge':x.source==='subscription'?'Paid':x.source==='default'?'Default plan':'—'}</dd></div><div><dt>Limits</dt><dd>{x.full?'None':`${x.maxUsers?`${x.maxUsers} team members`:'Any team'} · ${x.maxCompanies?`${x.maxCompanies} compan${x.maxCompanies===1?'y':'ies'}`:'up to 5 companies'}`}</dd></div></dl>
    <p class="label">{x.full?'Every feature of AnnexOne.':`It opens ${(x.features??[]).map(f=>featureLabels[f]??f).join(', ')||'the basics'}. Customers, products, metal stock, settings and devices are in every plan.`}</p>
    {#if x.ended}<p>Your subscription ended on {dayOf(new Date(new Date(x.ended).getTime()-1000).toISOString())}; you are on {x.source==='default'?'the default plan':'every feature until AnnexOne sets a default plan'}.</p>{/if}
    <p class="label">To change your plan, <a class="underline underline-offset-2" href="/care?tab=problems">report a problem</a> about your plan to AnnexOne.</p>
   </SettingsCard>{/if}
   {#if !store.user.username}<SettingsCard>
    {@render head('Username','Sign in with it, and other businesses find you by it. It cannot change later, and only one account can hold it.')}
    <form class="grid max-w-sm gap-2" onsubmit={saveUsername}>
     <Input bind:value={username} aria-label="Username" required pattern={patterns.username} minlength={3} maxlength={30} autocapitalize="none" autocomplete="username" placeholder="ramesh.patel" title="3–30 letters, numbers, dots, hyphens or underscores"/>
     {#if nameError}<p class="text-destructive" role="alert">{nameError}</p>{/if}
     <Button type="submit" class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" disabled={nameBusy}><Check data-icon="inline-start"/>{nameBusy?'Saving…':'Save username'}</Button>
    </form>
   </SettingsCard>{/if}
   <SettingsCard>
    {@render head('Change password',`It takes your current password and a code sent to ${store.user.email}. This signs out your other devices, so anyone using your old password is out too; this one stays signed in. If someone else chose your first password, change it now. Once you have a main device (see Devices and safety), change it there.`)}
    <form class="grid max-w-sm gap-2" onsubmit={changePassword}>
     <label class="grid gap-1.5"><span class="label">Current password</span><Input bind:value={pass.current} type="password" required maxlength={72} autocomplete="current-password" disabled={pass.sent}/></label>
     <label class="grid gap-1.5"><span class="label">New password (8–72 characters)</span><Input bind:value={pass.next} type="password" required minlength={8} maxlength={72} autocomplete="new-password" disabled={pass.sent}/></label>
     <label class="grid gap-1.5"><span class="label">New password again</span><Input bind:value={pass.again} type="password" required minlength={8} maxlength={72} autocomplete="new-password" disabled={pass.sent}/></label>
     {#if pass.sent}<label class="grid gap-1.5"><span class="label">The 6-digit code emailed to {store.user.email}</span><Input bind:value={pass.code} required inputmode="numeric" pattern={"[0-9]{6}"} maxlength={6} autocomplete="one-time-code"/></label>{/if}
     {#if passError}<p class="text-destructive" role="alert">{passError}</p>{/if}
     <div class="flex flex-wrap gap-2"><Button type="submit" variant="outline" class="max-sm:w-full" disabled={passBusy}><Check data-icon="inline-start"/>{passBusy?'Please wait…':pass.sent?'Change password':'Email me a code'}</Button>{#if pass.sent}<Button type="button" variant="ghost" class="max-sm:w-full" disabled={passBusy} onclick={()=>{pass={...noPass};passError=''}}>Start over</Button>{/if}</div>
    </form>
   </SettingsCard>
   <SettingsCard danger>
    <div class="grid gap-0.5"><h3 class="text-destructive font-semibold">Delete account</h3>
     <p class="label">{store.user.role==='owner'?(store.firms.length>1?`Your account runs ${store.firms.length} companies (${store.firms.map(f=>f.name).join(', ')}): deleting it deletes every one of them with every record, file, backup and team account.`:`Your account is ${store.company.name}: deleting it deletes the business with every record, file, backup and team account.`):'Only your own account is deleted; the business and its data stay.'} It takes your password and a code sent to {store.user.email}. The account is then locked for 15 days and every device is signed out; to keep it, sign in before then and tick Keep my account. After 15 days it is deleted for good.</p></div>
    {#if store.user.root}<p class="font-medium">This is the root account of AnnexOne, the only one this server will ever have, so it cannot be deleted.</p>
    {:else if !del.open}<Button type="button" variant="outline" class="text-destructive justify-self-start" onclick={()=>del.open=true}><Trash2 data-icon="inline-start"/>Delete my account…</Button>
    {:else}<form class="grid max-w-xl gap-2" onsubmit={deleteStep}>
     <label class="grid gap-1.5"><span class="label">Step 1: your password</span><Input bind:value={del.password} type="password" required maxlength={72} autocomplete="current-password" disabled={del.sent}/></label>
     {#if del.sent}<label class="grid gap-1.5"><span class="label">Step 2: the 6-digit code emailed to {store.user.email}</span><Input bind:value={del.code} required inputmode="numeric" pattern={"[0-9]{6}"} maxlength={6} autocomplete="one-time-code"/></label>{/if}
     {#if del.error}<p class="text-destructive" role="alert">{del.error}</p>{/if}
     <div class="flex flex-wrap gap-2"><Button type="submit" variant="destructive" disabled={del.busy}>{del.busy?'Please wait…':del.sent?'Delete my account in 15 days':'Email me a code'}</Button><Button type="button" variant="outline" onclick={()=>del={password:'',code:'',sent:false,busy:false,error:'',open:false}}>Cancel</Button></div>
    </form>{/if}
   </SettingsCard>
  {/if}
 {/if}</Tabs.Content>

 <Tabs.Content value="devices" class="grid min-w-0 gap-4">{#if drawn.has('devices')}
  {@render top('Devices and safety','Where your account is signed in and the M-Pins kept on each device.')}
  <SettingsCard><Devices {store} {logout}/></SettingsCard>
 {/if}</Tabs.Content>
 </div>
</Tabs.Root>
