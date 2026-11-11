<script lang="ts">
 import { Tabs } from 'bits-ui';
 import { ArrowLeft, Building, Check, ChevronRight, Eye, KeyRound, LockKeyhole, LockKeyholeOpen, LogOut, Plus, Printer, Save, Trash2 } from '@lucide/svelte';
 import { cn } from '$lib/utils';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { route, go } from '$lib/router.svelte';
 import { settingsTabsFor } from '$lib/menu';
 import { blankRecord, businessTypes, maxFirms, grams, imageSrc, printOf, pageSizes, copyNames, printParts, printAccents, imitationMetals, metalName, metalStock, fineOf, type ERPRecord, type LabelSize, type Metal, type MetalSetting, type PrintAccent } from '$lib/types';
 import { patterns, upper, validPhone, validGSTIN, validEmail, title, titleWords } from '$lib/validate';
 import { labelPresets, marginFor, getLabelSize, setLabelSize, printLabels, printRackSheets, type LabelUse } from '$lib/labels';
 import Devices from './Devices.svelte';
 import SignaturePad from './SignaturePad.svelte';
 import SignInSafety from './SignInSafety.svelte';
 let {store, canEdit, logout}:{store:WorkspaceStore;canEdit:boolean;logout:()=>void}=$props();
 // The open tab is in the address (/settings?tab=printing), so it survives a reload and can be linked. Each tab is a column of cards,
 // one card for each feature, with the tab's Save under them.
 let tabs=$derived(settingsTabsFor(store.user));
 let tab=$derived(tabs.some(([v])=>v===route.query.get('tab'))?route.query.get('tab')!:'business');
 // Phones (below md): /settings lists the sections like a phone's own settings, and a section opens on its own page with a way back.
 // Wide screens keep the menu on the left beside the open section.
 let chosen=$derived(tabs.some(([v])=>v===route.query.get('tab')));
 // From the list a section opens as a new page (Back returns to the list); between sections it replaces the address.
 function open(v:string){go(`/settings?tab=${v}`,chosen);if(!chosen)scrollTo({top:0})}
 let tabLabel=$derived(tabs.find(([v])=>v===tab)?.[1]??'Settings');
 const card='grid min-w-0 gap-4 rounded-lg border bg-white p-4 sm:p-5';
 let labelSizes=$state({rack:getLabelSize('rack'),product:getLabelSize('product')});let busy=$state(false);let error=$state('');
 const setSize=(use:LabelUse,size:LabelSize)=>{labelSizes[use]=size;setLabelSize(use,size)};
 const testLabel=(use:LabelUse)=>use==='rack'?printRackSheets([{...blankRecord('racks'),name:'A-01',code:'RAC-TEST'}],[],labelSizes.rack):printLabels([{qr:'TEST-LABEL',title:'Test label',lines:[`${labelSizes.product.w} × ${labelSizes.product.h} mm`,'AnnexPrime']}],labelSizes.product);
 // Your own sign-in name; the API refuses one someone else holds.
 let username=$state((()=>store.user?.username||'')());let nameBusy=$state(false);let nameError=$state('');
 async function saveUsername(e:SubmitEvent){e.preventDefault();nameBusy=true;nameError='';try{toast.success((await store.updateAccount(username.trim().toLowerCase())).message)}catch(err){nameError=(err as Error).message}finally{nameBusy=false}}
 // A new password signs out your other devices, so anyone using the old one is out; this device stays signed in.
 // Delete account: the password sends a code to the account's email; both lock the account for 15 days, then it goes for good.
 let del=$state({password:'',code:'',sent:false,busy:false,error:'',open:false});
 async function deleteStep(e:SubmitEvent){e.preventDefault();del.error='';del.busy=true;try{if(!del.sent){toast.success((await store.deleteCode(del.password)).message);del.sent=true}else{toast.success((await store.deleteAccount(del.password,del.code)).message,{duration:15000});go('/login')}}catch(err){del.error=(err as Error).message}finally{del.busy=false}}
 let pass=$state({current:'',next:'',again:''});let passBusy=$state(false);let passError=$state('');
 async function changePassword(e:SubmitEvent){e.preventDefault();passError='';if(pass.next!==pass.again){passError='The two new passwords do not match.';return}passBusy=true;try{const reply=await store.changePassword(pass.current,pass.next);toast.success(reply.message);pass={current:'',next:'',again:''}}catch(err){passError=(err as Error).message}finally{passBusy=false}}
 let c=$derived(store.company);
 // Companies (owner only): register another company on this account; each has its own GSTIN, details, settings, team and books.
 // Only the registered company has a password (the account's); every other one is locked with an M-Pin of its own, the same on every
 // device, set, changed or removed here with the account's password.
 let firmBusy=$state(false);let firmError=$state('');
 const pinRule=/^[0-9]{4,6}$/;
 async function switchTo(id:string){try{await store.switchFirm(id)}catch(err){toast.error((err as Error).message)}}
 async function register(e:SubmitEvent){e.preventDefault();firmError='';const form=e.currentTarget as HTMLFormElement;const {confirm:again,mpin,...f}=Object.fromEntries(new FormData(form)) as Record<string,string>;
  if(!validPhone(f.phone)){firmError='Enter a valid phone number: 7–15 digits.';return}
  if(!validGSTIN(f.gstin)){firmError='GSTIN must be 15 characters, like 24ABCDE1234F1Z5.';return}
  if(!pinRule.test(mpin)){firmError='The M-Pin is 4 to 6 digits.';return}
  if(mpin!==again){firmError='The two M-Pins do not match.';return}
  firmBusy=true;try{const reply=await store.addFirm({...f,mpin});for(const n of ['name','gstin','pan','mpin','confirm'])(form.elements.namedItem(n) as HTMLInputElement).value='';toast.success(reply.message,{action:{label:'Switch to it',onClick:()=>void switchTo(reply.data.id)}})}catch(err){firmError=(err as Error).message}finally{firmBusy=false}}
 // A firm's own M-Pin, set, changed or (remove) taken off with the account's password; other sign-ins then need the new one.
 let firmPin=$state({id:'',remove:false,current:'',next:'',again:'',busy:false,error:''});
 const pinFor=(id:string,remove=false)=>{firmPin={id:firmPin.id===id&&firmPin.remove===remove?'':id,remove,current:'',next:'',again:'',busy:false,error:''}};
 async function saveFirmPin(e:SubmitEvent){e.preventDefault();firmPin.error='';
  if(!firmPin.remove&&!pinRule.test(firmPin.next)){firmPin.error='The M-Pin is 4 to 6 digits.';return}
  if(!firmPin.remove&&firmPin.next!==firmPin.again){firmPin.error='The two M-Pins do not match.';return}
  firmPin.busy=true;try{toast.success((await store.setFirmPin(firmPin.id,firmPin.next,firmPin.current,firmPin.remove)).message);pinFor('')}catch(err){firmPin.error=(err as Error).message}finally{firmPin.busy=false}}
 // Print settings belong to the company: everyone's printouts and PDFs follow them. The bank is always there to type into; blank is none.
 let ps=$state((()=>{const p=printOf(store.company);return {...p,accent:p.accent??'',textSize:p.textSize??'',margin:p.margin??'',terms:p.terms??'',footer:p.footer??'',upi:p.upi??'',bank:{name:'',holder:'',account:'',ifsc:'',branch:'',...p.bank}}})());
 let printBusy=$state(false);let printError=$state('');
 // A sample invoice with the settings as they are on screen, saved or not, in a new tab opened by the click itself.
 let previewing=$state(false);
 const printInput=()=>({...$state.snapshot(ps),copies:copyNames.filter(x=>ps.copies.includes(x))});
 async function preview(){const tab=window.open('','_blank');previewing=true;printError='';try{const {previewPrintPDF}=await import('$lib/pdf');await previewPrintPDF({...c,print:printInput()},store.metal,tab)}catch(err){tab?.close();printError=(err as Error).message}finally{previewing=false}}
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
 // What this browser sees holding a saved metal: its records, a party's amount or fine in it, metal stock. The API also counts deleted records.
 const holds=(r:ERPRecord,name:string)=>r.metal===name||!!r.metals?.includes(name)||(r.kind==='customers'||r.kind==='employees')&&[fineOf(r,name),fineOf(r,name,true),r.openingAmounts?.[name],r.closingAmounts?.[name]].some(Boolean);
 const inUse=(name:string)=>saved.metals.some(m=>m.name===name)&&(metalStock(c,name)!==0||store.data.records.some(r=>holds(r,name)));
 // Each metal's default rates (₹ a gram) and wastages (%), for Statistics' profit where a product has none; stored in paise and hundredths of a percent.
 const profitKeys=[['saleRatePaise','Sale rate (₹ / g)'],['purchaseRatePaise','Purchase rate (₹ / g)'],['saleWastageBps','Sale wastage (%)'],['purchaseWastageBps','Purchase wastage (%)']] as const;
 function addImitation(){for(const n of imitationMetals)if(!metalNames.some(x=>x.toLowerCase()===n.toLowerCase()))addMetal(n,'imitation')}
 // The working month and day a new employee cost estimate starts with; blank: 26 days and 8 hours.
 let workDays=$state<number|undefined>(saved.workDays||undefined);let workHours=$state<number|undefined>(saved.workMinutes?saved.workMinutes/60:undefined);
 let lowMail=$state(saved.lowStockMail);let mailTo=$state(saved.mailTo.join(', '));let setBusy=$state(false);let setError=$state('');
 // Annex Ecosystem: invoices go to and come from other companies on AnnexPrime unless turned off.
 let aesSend=$state(!saved.aesSendOff);let aesReceive=$state(!saved.aesReceiveOff);
 // Low rack alert: the default weight; blank is no alert.
 let rackLow=$state<number|undefined>(saved.rackLowMg?saved.rackLowMg/1000:undefined);
 // Rack auto-remove: the weight, and 1, 2, 6 or 12 months or a number of days.
 let rackClear=$state(saved.rackClear);let rackGrams=$state<number|undefined>(saved.rackClearMg?saved.rackClearMg/1000:undefined);
 let rackTime=$state(saved.rackClearUnit==='days'?'days':String(saved.rackClearAfter));let rackDays=$state<number|undefined>(saved.rackClearUnit==='days'?saved.rackClearAfter:30);
 const rackTimes=[['1','1 month'],['2','2 months'],['6','6 months'],['12','12 months'],['days','Days']];
 let rackWait=$derived(rackTime==='days'?`${rackDays||0} day${rackDays===1?'':'s'}`:rackTimes.find(([v])=>v===rackTime)?.[1]);
 const toggle=(list:string[],key:string,on:boolean)=>on?[...list,key]:list.filter(x=>x!==key);
 const sample=(n:number)=>`${(12345.678).toLocaleString('en-IN',{minimumFractionDigits:n,maximumFractionDigits:n})} g`;
 async function uploadSign(e:Event){const input=e.currentTarget as HTMLInputElement;const file=input.files?.[0];if(!file)return;printBusy=true;printError='';try{ps.signImage=await store.addImage(file,'signatures')}catch(err){printError=(err as Error).message}finally{printBusy=false;input.value=''}}
 // The business's logo prints at the top left of every document, beside its name.
 async function uploadLogo(e:Event){const input=e.currentTarget as HTMLInputElement;const file=input.files?.[0];if(!file)return;printBusy=true;printError='';try{ps.logoImage=await store.addImage(file,'logos')}catch(err){printError=(err as Error).message}finally{printBusy=false;input.value=''}}
 // A signature drawn on the pad is stored like an uploaded one; Save print settings puts it on documents.
 let padOpen=$state(false);
 async function drawnSign(file:File){ps.signImage=await store.addImage(file,'signatures');padOpen=false;toast.success('Signature ready. Save print settings to use it.')}
 async function savePrint(){printError='';if(!ps.copies.length){printError='Choose at least one copy to print.';return}
  if(ps.upi.trim()&&!/^[a-zA-Z0-9._-]{2,64}@[a-zA-Z0-9.]{2,64}$/.test(ps.upi.trim())){printError='Enter a UPI ID like shop@okaxis, or leave it blank.';return}
  if(ps.bank.ifsc.trim()&&!/^[A-Za-z]{4}0[A-Za-z0-9]{6}$/.test(ps.bank.ifsc.trim())){printError='An IFSC is 11 characters, like SBIN0001234.';return}
  if(ps.bank.account.trim()&&!/^[0-9 ]{6,24}$/.test(ps.bank.account.trim())){printError='An account number is 6 to 20 digits.';return}
  printBusy=true;try{toast.success((await store.updatePrint(printInput())).message)}catch(err){printError=(err as Error).message}finally{printBusy=false}}
 async function saveSettings(){setError='';const emails=mailTo.split(',').map(x=>x.trim()).filter(Boolean);
  if(emails.some(x=>!validEmail(x))||emails.length>5){setError='Enter up to 5 valid email addresses, separated by commas.';return}
  const days=rackTime==='days';if(rackClear&&(!((rackGrams||0)>=0.001)||(days&&!(Number.isInteger(rackDays)&&rackDays!>=1&&rackDays!<=3650)))){setError='Enter a weight above zero and, for days, 1 to 3650.';return}
  if((rackLow||0)<0){setError='Enter a low rack weight of zero or more.';return}
  if((workDays&&!(Number.isInteger(workDays)&&workDays>=1&&workDays<=31))||(workHours&&!(workHours>=0.5&&workHours<=24))){setError='Working days are 1–31 a month and working hours ½–24 a day.';return}
  const metals=metalRows.map(m=>({...m,name:titleWords(m.name)}));
  if(!metals.length){setError='Keep at least one metal.';return}
  if(metals.some(m=>!metalName.test(m.name))){setError='A metal is named in 2–30 letters, digits, spaces or hyphens, starting with a letter.';return}
  if(new Set(metals.map(m=>m.name.toLowerCase())).size!==metals.length){setError='Two metals have the same name.';return}
  // A removed metal the app opened in gives way to the first one left.
  const metal=mode==='both'?(metals.some(m=>m.name===opensIn)?opensIn:metals[0].name):mode;if(!metals.some(m=>m.name===metal)){setError='Choose the metal the app opens in from the list.';return}
  setBusy=true;try{toast.success((await store.updateSettings({metal,oneMetal:mode!=='both',weightDecimals:metals[0].decimals,metals,lowStockMail:lowMail,mailTo:emails,rackClear,rackClearMg:Math.round((rackGrams||0)*1000),rackClearAfter:days?rackDays||30:Number(rackTime),rackClearUnit:days?'days':'months',rackLowMg:Math.round((rackLow||0)*1000),aesSendOff:!aesSend,aesReceiveOff:!aesReceive,workDays:workDays||0,workMinutes:Math.round((workHours||0)*60)})).message)}catch(err){setError=(err as Error).message}finally{setBusy=false}}
 async function save(e:SubmitEvent){e.preventDefault();error='';const f=Object.fromEntries(new FormData(e.currentTarget as HTMLFormElement)) as Record<string,string>;
  if(!validPhone(f.phone)){error='Enter a valid business phone number: 7–15 digits.';return}
  if(!validGSTIN(f.gstin)){error='GSTIN must be 15 characters, like 24ABCDE1234F1Z5.';return}
  busy=true;try{toast.success((await store.updateCompany({...c,...f})).message)}catch(err){error=(err as Error).message}finally{busy=false}}
</script>
{#snippet onlyAdmins(what:string)}<p class="label">Only the owner and administrators can change {what}.</p>{/snippet}
{#snippet head(heading:string,note?:string)}<div class="grid gap-0.5"><h3 class="font-semibold">{heading}</h3>{#if note}<p class="label">{note}</p>{/if}</div>{/snippet}
{#snippet top(heading:string,note:string)}<div class="grid gap-0.5 px-0.5"><h2 class="text-lg font-semibold">{heading}</h2><p class="label">{note}</p></div>{/snippet}
<!-- One Save for a tab that saves the company's working settings, under its cards. -->
{#snippet settingsSave(what:string,on:string)}
 {#if setError&&tab===on}<p class="text-destructive" role="alert">{setError}</p>{/if}
 {#if canEdit}<Button class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" onclick={saveSettings} disabled={setBusy}><Save data-icon="inline-start"/>{setBusy?'Saving…':'Save'}</Button>{:else}{@render onlyAdmins(what)}{/if}
{/snippet}
{#snippet labelFields(use:LabelUse,heading:string,note:string)}{@const s=labelSizes[use]}<section class={cn(card,'sm:grid-cols-4')}>
 <div class="sm:col-span-4">{@render head(heading,note)}</div>
 <label class="grid gap-1.5 sm:col-span-4"><span class="label">Paper size</span><select class="select" value={labelPresets.find(p=>p.w===s.w&&p.h===s.h)?.name??'custom'} onchange={e=>{const p=labelPresets.find(x=>x.name===e.currentTarget.value);if(p)setSize(use,{w:p.w,h:p.h,m:marginFor(p.w,p.h)})}}>{#each labelPresets as p}<option value={p.name}>{p.name}</option>{/each}<option value="custom">Custom size</option></select></label>
 <label class="grid gap-1.5"><span class="label">Width (mm)</span><Input type="number" min="10" max="300" step="0.1" value={s.w} onchange={e=>{const w=Number(e.currentTarget.value);if(w>=10&&w<=300)setSize(use,{...s,w})}}/></label>
 <label class="grid gap-1.5"><span class="label">Height (mm)</span><Input type="number" min="10" max="300" step="0.1" value={s.h} onchange={e=>{const h=Number(e.currentTarget.value);if(h>=10&&h<=300)setSize(use,{...s,h})}}/></label>
 <label class="grid gap-1.5"><span class="label">Margin (mm)</span><Input type="number" min="0" max="20" step="0.5" value={s.m} onchange={e=>{const m=Number(e.currentTarget.value);if(m>=0&&m<=20)setSize(use,{...s,m})}}/></label>
 <div class="grid content-end"><Button variant="outline" onclick={()=>testLabel(use)}><Printer data-icon="inline-start"/>Print test label</Button></div>
</section>{/snippet}
<!-- Wide screens: the sections are a menu on the left. Phones: /settings is the list of sections, each opening on its own page with
     "All settings" to go back; grid-cols-1 keeps a wide table inside its card instead of widening the page. -->
<Tabs.Root value={tab} onValueChange={open} class="grid max-w-5xl grid-cols-1 items-start gap-4 md:grid-cols-[13rem_minmax(0,1fr)] md:gap-6">
 <Tabs.List class={cn('no-print flex flex-col gap-1 md:sticky md:top-20',chosen?'max-md:hidden':'max-md:gap-0 max-md:divide-y max-md:overflow-hidden max-md:rounded-lg max-md:border max-md:bg-white')} aria-label="Settings">
  {#each tabs as [value,label,Icon] (value)}<Tabs.Trigger {value} onclick={()=>{if(!chosen&&value===tab)open(value)}} class="flex shrink-0 items-center gap-2 rounded-md px-3 py-2 text-left text-sm font-medium text-muted-foreground hover:bg-muted hover:text-black max-md:gap-3 max-md:rounded-none max-md:px-4 max-md:py-3.5 max-md:text-[15px] max-md:text-black md:data-[state=active]:bg-black md:data-[state=active]:text-white"><Icon class="size-4 max-md:size-5 max-md:text-muted-foreground"/>{label}<ChevronRight class="text-muted-foreground ml-auto size-4 md:hidden"/></Tabs.Trigger>{/each}
 </Tabs.List>
 <div class={cn('grid min-w-0 gap-3',!chosen&&'max-md:hidden')}>
 <a href="/settings" class="no-print label flex items-center gap-1.5 justify-self-start py-1 text-sm hover:text-black md:hidden" aria-label={`All settings (now ${tabLabel})`}><ArrowLeft class="size-4"/>All settings</a>

 <Tabs.Content value="business" class="grid min-w-0 gap-4">
  {@render top('Business','Who the business is: printed on statements, bills and record printouts.')}
  <section class={card}>
   {@render head('Business details',`Company ID: ${c.slug}`)}
   <form class="grid gap-4" onsubmit={save}>
    <fieldset class="grid gap-4 sm:grid-cols-2" disabled={!canEdit||busy}>
     <label class="grid gap-1.5 sm:col-span-2"><span class="label">Business name</span><Input name="name" value={c.name} required minlength={2} maxlength={100} oninput={title}/></label>
     <label class="grid gap-1.5"><span class="label">Business type</span><select class="select" name="businessType" value={c.businessType||'Retailer'}>{#each businessTypes as t}<option>{t}</option>{/each}</select></label>
     <label class="grid gap-1.5"><span class="label">Business email</span><Input name="email" type="email" value={c.email} required maxlength={254}/></label>
     <label class="grid gap-1.5"><span class="label">Phone</span><Input name="phone" type="tel" value={c.phone} required pattern={patterns.phone}/></label>
     <label class="grid gap-1.5"><span class="label">GSTIN (optional)</span><Input name="gstin" value={c.gstin} pattern={patterns.gstin} maxlength={15} oninput={upper}/></label>
     <label class="grid gap-1.5"><span class="label">PAN (optional)</span><Input name="pan" value={c.pan} pattern={patterns.pan} maxlength={10} oninput={upper}/></label>
     <label class="grid gap-1.5"><span class="label">PIN code</span><Input name="pincode" value={c.pincode} required pattern={patterns.pincode} inputmode="numeric" maxlength={6}/></label>
     <label class="grid gap-1.5 sm:col-span-2"><span class="label">Address</span><Input name="address" value={c.address} required minlength={5} maxlength={500}/></label>
     <label class="grid gap-1.5"><span class="label">City</span><Input name="city" value={c.city} required minlength={2} maxlength={80} oninput={title}/></label>
     <label class="grid gap-1.5"><span class="label">State</span><Input name="state" value={c.state} required minlength={2} maxlength={80} oninput={title}/></label>
    </fieldset>
    {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
    {#if canEdit}<Button type="submit" class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" disabled={busy}><Save data-icon="inline-start"/>{busy?'Saving…':'Save business details'}</Button>{:else}{@render onlyAdmins('business details')}{/if}
   </form>
  </section>
  <section class={card}>
   {@render head('Fine in metal stock','The company’s own metal, moved by metal stock entries and fine payments.')}
   <dl class="facts">{#each store.settings.metals as m (m.name)}<div><dt>{m.name}</dt><dd class="tabular-nums">{m.type==='imitation'?'No fine (imitation)':grams(metalStock(c,m.name))}</dd></div>{/each}</dl>
  </section>
 </Tabs.Content>

 <Tabs.Content value="companies" class="grid min-w-0 gap-4">
  {@render top('Companies',`Your account runs up to ${maxFirms} companies, each with its own GSTIN, business details, logo, settings, team and books. The company you registered opens with your account's password; every other one has no password, only an M-Pin of its own.`)}
  <section class={card}>
   {@render head('Your companies','Switch company from the top of the sidebar. A company locked with its M-Pin asks for it the first time you switch to it after signing in, on every device; five wrong M-Pins lock it for 15 minutes. One without an M-Pin opens with your account’s password. Signing in again starts in the company you were last working in.')}
   <ul class="grid gap-2">{#each store.firms as f (f.id)}<li class="grid gap-3 rounded-md border px-3 py-2">
    <div class="flex flex-wrap items-center gap-3"><Building class="text-muted-foreground size-5 shrink-0"/><div class="min-w-0 flex-1"><div class="truncate font-medium">{f.name}{f.main?' · registered first':''}</div><div class="label flex flex-wrap items-center gap-x-1.5">{#if f.main}<KeyRound class="size-3.5"/>Opens with your account’s password{:else if f.locked}<LockKeyhole class="size-3.5"/>Locked with its own {f.pin}-digit M-Pin{:else}<LockKeyholeOpen class="size-3.5"/>No M-Pin yet: opens with your account’s password{/if}<span>· {[f.gstin||'No GSTIN',f.city].filter(Boolean).join(' · ')}</span></div></div>
     {#if !f.main}<Button size="sm" variant="ghost" aria-expanded={firmPin.id===f.id&&!firmPin.remove} onclick={()=>pinFor(f.id)}><KeyRound data-icon="inline-start"/>{f.locked?'Change M-Pin':'Set M-Pin'}</Button>
      {#if f.locked}<Button size="sm" variant="ghost" aria-expanded={firmPin.id===f.id&&firmPin.remove} onclick={()=>pinFor(f.id,true)}><LockKeyholeOpen data-icon="inline-start"/>Remove M-Pin</Button>{/if}{/if}
     {#if f.id===c.id}<span class="label inline-flex items-center gap-1"><Check class="size-4"/>Working here</span>{:else}<Button size="sm" variant="outline" onclick={()=>switchTo(f.id)}>{#if !f.open}<LockKeyhole data-icon="inline-start"/>{/if}Switch</Button>{/if}</div>
    {#if firmPin.id===f.id}<form class="grid gap-3 border-t pt-3 sm:grid-cols-3" onsubmit={saveFirmPin}>
     <label class="grid gap-1.5"><span class="label">Your account’s password</span><Input type="password" bind:value={firmPin.current} required maxlength={72} autocomplete="current-password"/></label>
     {#if !firmPin.remove}<label class="grid gap-1.5"><span class="label">New M-Pin of {f.name} (4–6 digits)</span><Input type="password" bind:value={firmPin.next} required inputmode="numeric" pattern={'[0-9]{4,6}'} minlength={4} maxlength={6} autocomplete="off" class="tracking-[0.4em]"/></label>
      <label class="grid gap-1.5"><span class="label">Confirm it</span><Input type="password" bind:value={firmPin.again} required inputmode="numeric" pattern={'[0-9]{4,6}'} minlength={4} maxlength={6} autocomplete="off" class="tracking-[0.4em]"/></label>
      <p class="label sm:col-span-3">Not a run like 1111 or 1234. Your other devices then need the new M-Pin to open {f.name}; a device working in it is signed out, and the sign-in M-Pins other devices keep for it are removed.</p>
     {:else}<p class="label sm:col-span-2 sm:self-end">{f.name} then opens with your account’s password, on every device, with no M-Pin.</p>{/if}
     {#if firmPin.error}<p class="text-destructive sm:col-span-3" role="alert">{firmPin.error}</p>{/if}
     <div class="flex gap-2 sm:col-span-3"><Button type="submit" variant={firmPin.remove?'destructive':'default'} disabled={firmPin.busy}>{firmPin.busy?'Saving…':firmPin.remove?'Remove M-Pin':'Save M-Pin'}</Button><Button type="button" variant="ghost" onclick={()=>pinFor('')}>Cancel</Button></div>
    </form>{/if}
   </li>{/each}</ul>
  </section>
  <section class={card}>
   {#if store.firms.length<maxFirms}
    {@render head('Register another company','It starts empty with the default settings; switch to it to add its logo, settings, team and records. It has no password: its M-Pin opens it.')}
    <form class="grid gap-4" onsubmit={register}>
     <fieldset class="grid gap-4 sm:grid-cols-2" disabled={firmBusy}>
      <label class="grid gap-1.5 sm:col-span-2"><span class="label">Company name</span><Input name="name" required minlength={2} maxlength={100} oninput={title} placeholder="Shreeji Silver"/></label>
      <label class="grid gap-1.5"><span class="label">Business type</span><select class="select" name="businessType">{#each businessTypes as t}<option selected={t===c.businessType}>{t}</option>{/each}</select></label>
      <label class="grid gap-1.5"><span class="label">Business email (yours, or one only this company uses)</span><Input name="email" type="email" required maxlength={254} value={store.user?.email??''}/></label>
      <label class="grid gap-1.5"><span class="label">Phone</span><Input name="phone" type="tel" required pattern={patterns.phone} value={c.phone??''}/></label>
      <label class="grid gap-1.5"><span class="label">GSTIN (optional, its own)</span><Input name="gstin" pattern={patterns.gstin} maxlength={15} oninput={upper}/></label>
      <label class="grid gap-1.5"><span class="label">PAN (optional)</span><Input name="pan" pattern={patterns.pan} maxlength={10} oninput={upper}/></label>
      <label class="grid gap-1.5"><span class="label">PIN code</span><Input name="pincode" required pattern={patterns.pincode} inputmode="numeric" maxlength={6} value={c.pincode??''}/></label>
      <label class="grid gap-1.5 sm:col-span-2"><span class="label">Address</span><Input name="address" required minlength={5} maxlength={500} value={c.address??''}/></label>
      <label class="grid gap-1.5"><span class="label">City</span><Input name="city" required minlength={2} maxlength={80} oninput={title} value={c.city??''}/></label>
      <label class="grid gap-1.5"><span class="label">State</span><Input name="state" required minlength={2} maxlength={80} oninput={title} value={c.state??''}/></label>
      <label class="grid gap-1.5"><span class="label">Company M-Pin (4–6 digits, not 1111 or 1234)</span><Input name="mpin" type="password" required inputmode="numeric" pattern={'[0-9]{4,6}'} minlength={4} maxlength={6} autocomplete="off" class="tracking-[0.4em]"/></label>
      <label class="grid gap-1.5"><span class="label">Confirm the M-Pin</span><Input name="confirm" type="password" required inputmode="numeric" pattern={'[0-9]{4,6}'} minlength={4} maxlength={6} autocomplete="off" class="tracking-[0.4em]"/></label>
     </fieldset>
     {#if firmError}<p class="text-destructive" role="alert">{firmError}</p>{/if}
     <Button type="submit" class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" disabled={firmBusy}><Plus data-icon="inline-start"/>{firmBusy?'Registering…':'Register company'}</Button>
    </form>
   {:else}{@render head('Register another company',`Your account runs ${maxFirms} companies, the most it can.`)}{/if}
  </section>
 </Tabs.Content>

 <Tabs.Content value="working" class="grid min-w-0 gap-4">
  {@render top('Metal and weights','How the business works, for everyone in it.')}
  <fieldset class="grid min-w-0 gap-4" disabled={!canEdit||setBusy}>
   <section class={card}>
    {@render head('Metals','Add precious metals, or imitation ones such as Brass. Each metal is kept apart: its own products, racks, bills, payments, customer balances and metal stock, and nothing of one metal shows in another; a new metal starts empty. An imitation metal has no touch: no fine, no stock per touch and no stock groups; its stock and racks hold weight and pieces. Any metal, Gold and Silver too, can be removed while nothing holds it; one in use cannot be renamed, removed or change type. At least one metal stays.')}
    <div class="grid gap-2 xl:hidden">{#each metalRows as m,i (i)}{@const used=inUse(m.name)}
     <div class="grid gap-3 rounded-md border p-3">
      <div class="flex items-center gap-2"><span class={['metal-dot',m.name.toLowerCase()]}></span>{#if builtIn(m)||used}<span class="font-medium">{m.name}</span>{:else}<Input class="min-w-0 flex-1" aria-label="Metal name" maxlength={30} bind:value={m.name} placeholder="Brass"/>{/if}<span class="label ml-auto shrink-0 tabular-nums">{m.type==='imitation'?'No fine':`Stock ${grams(metalStock(c,m.name))}`}</span></div>
      <div class="grid grid-cols-2 gap-2">
       <div class="grid gap-1"><span class="label">Type</span>{#if builtIn(m)}<span class="py-1.5">Precious</span>{:else if used}<span class="py-1.5 capitalize">{m.type}</span>{:else}<select class="select" aria-label="Type" bind:value={m.type}><option value="precious">Precious</option><option value="imitation">Imitation</option></select>{/if}</div>
       <label class="grid gap-1"><span class="label">Show weights in</span><select class="select" bind:value={m.unit}><option value="g">Grams (g)</option><option value="kg">Kilograms (kg)</option></select></label>
       <label class="col-span-2 grid gap-1"><span class="label">Decimals (precision)</span><select class="select" bind:value={m.decimals}>{#each [0,1,2,3] as n}<option value={n}>{n} · {sample(n)}</option>{/each}</select></label>
      </div>
      {#if used}<span class="label" title="Products, racks, bills, payments, balances or metal stock hold it">In use: it cannot be renamed or removed</span>{:else}<Button type="button" size="sm" variant="outline" class="justify-self-start" disabled={metalRows.length<2} title={metalRows.length<2?'At least one metal stays':''} onclick={()=>metalRows.splice(i,1)}>Remove {m.name||'metal'}</Button>{/if}
     </div>
    {/each}</div>
    <div class="hidden overflow-x-auto rounded-md border px-2 xl:block"><table class="data-table w-full"><thead><tr><th>Name</th><th>Type</th><th>Decimals (precision)</th><th>Show weights in</th><th>Metal stock</th><th></th></tr></thead><tbody>
     {#each metalRows as m,i (i)}{@const used=inUse(m.name)}<tr>
      <td><span class="flex items-center gap-1.5"><span class={['metal-dot',m.name.toLowerCase()]}></span>{#if builtIn(m)||used}<span class="font-medium">{m.name}</span>{:else}<Input class="min-w-32" aria-label="Metal name" maxlength={30} bind:value={m.name} placeholder="Brass"/>{/if}</span></td>
      <td>{#if builtIn(m)}Precious{:else if used}<span class="capitalize">{m.type}</span>{:else}<select class="select min-w-28" aria-label="Type" bind:value={m.type}><option value="precious">Precious</option><option value="imitation">Imitation</option></select>{/if}</td>
      <td><select class="select" aria-label="Decimals" bind:value={m.decimals}>{#each [0,1,2,3] as n}<option value={n}>{n} · {sample(n)}</option>{/each}</select></td>
      <td><select class="select" aria-label="Unit" bind:value={m.unit}><option value="g">Grams (g)</option><option value="kg">Kilograms (kg)</option></select></td>
      <td class="num">{m.type==='imitation'?'—':grams(metalStock(c,m.name))}</td>
      <td>{#if used}<span class="label" title="Products, racks, bills, payments, balances or metal stock hold it">In use</span>{:else}<Button type="button" size="sm" variant="ghost" disabled={metalRows.length<2} title={metalRows.length<2?'At least one metal stays':''} onclick={()=>metalRows.splice(i,1)}>Remove</Button>{/if}</td>
     </tr>{/each}
    </tbody></table></div>
    <div class="flex flex-wrap gap-2"><Button type="button" variant="outline" onclick={()=>addMetal()}>Add metal</Button>{#each ['Gold','Silver'].filter(n=>!metalNames.includes(n)) as n (n)}<Button type="button" variant="outline" onclick={()=>addMetal(n)}>Add {n}</Button>{/each}<Button type="button" variant="outline" onclick={addImitation} disabled={imitationMetals.every(n=>metalNames.some(x=>x.toLowerCase()===n.toLowerCase()))}>Add imitation metals ({imitationMetals.join(', ')})</Button></div>
    <span class="label">Decimals and unit change only how weights show on screen; entries, stock and PDFs stay in grams and keep every milligram.</span>
   </section>
   <section class={card}>
    {@render head('The metal switch',mode==='both'?'The metal switch in the header changes the metal for that browser tab.':`The app always works in ${mode.toLowerCase()}, without the metal switch.`)}
    <div class="grid gap-1.5"><span class="label">The business works in</span>
     <div class="flex flex-wrap gap-2" role="radiogroup" aria-label="The business works in">{#each [['both','All these metals'],...metalNames.map(n=>[n,`${n} only`])] as [value,label] (value)}<label class="choice"><input type="radio" class="sr-only" {value} bind:group={mode}/>{label}</label>{/each}</div>
    </div>
    {#if mode==='both'}<div class="grid gap-1.5"><span class="label">The app opens in</span>
     <div class="flex flex-wrap gap-2" role="radiogroup" aria-label="The app opens in">{#each metalNames as m (m)}<label class="choice"><input type="radio" class="sr-only" value={m} bind:group={opensIn}/><span class={['metal-dot',m.toLowerCase()]}></span>{m}</label>{/each}</div>
    </div>{/if}
   </section>
   <section class={card}>
    {@render head('Default rates for profit','Statistics works out this financial year’s profit from each product’s sale and purchase rates and wastages: fine from sale wastage − purchase wastage, the amount from sale rate − purchase rate, on the net weight sold. A product without a rate or wastage of its own uses its metal’s here.')}
    <div class="overflow-x-auto rounded-md border px-2"><table class="data-table w-full"><thead><tr><th>Metal</th>{#each profitKeys as [,label] (label)}<th>{label}</th>{/each}</tr></thead><tbody>
     {#each metalRows as m,i (i)}<tr><td class="font-medium whitespace-nowrap">{m.name||'New metal'}</td>
      {#each profitKeys as [key,label] (key)}<td>{#if m.type==='imitation'&&key.endsWith('Bps')}<span class="label">No touch</span>{:else}<Input class="min-w-24" type="number" min="0" max={key.endsWith('Bps')?100:undefined} step="0.01" inputmode="decimal" aria-label={`${m.name}: ${label}`} placeholder="0" value={m[key]?m[key]!/100:undefined} onchange={e=>m[key]=Math.round(Number(e.currentTarget.value||0)*100)}/>{/if}</td>{/each}
     </tr>{/each}
    </tbody></table></div>
   </section>
   <section class={card}>
    {@render head('Employee cost estimator','A new cost estimate of an employee (Cost marginer → Employees) starts with this working month and day; each estimate can change its own.')}
    <div class="grid gap-3 sm:grid-cols-3">
     <label class="grid gap-1.5"><span class="label">Working days a month</span><Input type="number" min="1" max="31" step="1" bind:value={workDays} placeholder="26"/></label>
     <label class="grid gap-1.5"><span class="label">Working hours a day</span><Input type="number" min="0.5" max="24" step="0.25" bind:value={workHours} placeholder="8"/></label>
     <div class="grid content-end"><Button variant="outline" href="/marginer?for=employees">Open the estimator</Button></div>
    </div>
   </section>
  </fieldset>
  {@render settingsSave('these settings','working')}
 </Tabs.Content>

 <Tabs.Content value="notifications" class="grid min-w-0 gap-4">
  {@render top('Notifications','Emails the business gets by itself.')}
  <section class={card}>
   {@render head('Low stock and low racks','Emails go out as soon as a sale, stock adjustment or rack change leaves a product at or under its minimum stock (the product’s own, or one of its stock groups’), or a rack at or under its low weight. Each one is emailed once each time it goes low.')}
   <fieldset class="grid gap-4" disabled={!canEdit||setBusy}>
    <label class="flex items-center gap-2"><input type="checkbox" bind:checked={lowMail}/>Email when stock or a rack is low</label>
    <label class="grid gap-1.5"><span class="label">Send to (up to 5, separated by commas; blank sends to the business email{c.email?`, ${c.email}`:''})</span><Input type="text" inputmode="email" maxlength={1300} disabled={!lowMail} bind:value={mailTo} placeholder={c.email||'owner@example.com'}/></label>
   </fieldset>
  </section>
  {@render settingsSave('notifications','notifications')}
 </Tabs.Content>

 <Tabs.Content value="aes" class="grid min-w-0 gap-4">
  {@render top('Annex Ecosystem','Invoices between businesses on AnnexPrime.')}
  <section class={card}>
   {@render head('Sending and receiving invoices','An invoice you save for a customer who is on AnnexPrime reaches them under AES invoices with a notification and an email to the addresses under Notifications. A customer with a username, or added with Find, gets theirs at once. A customer who only has a GSTIN gets theirs after you confirm the business under AES invoices, because a GSTIN is not proved. Invoices others made for you show there too, also those made before you joined, the same way.')}
   <fieldset class="grid gap-4" disabled={!canEdit||setBusy}>
    <label class="flex items-center gap-2"><input type="checkbox" bind:checked={aesSend}/>Send my invoices to customers on AnnexPrime</label>
    <label class="flex items-center gap-2"><input type="checkbox" bind:checked={aesReceive}/>Receive invoices from businesses on AnnexPrime</label>
    <span class="label">Turning one off stops new invoices, and those you edit while it is off are taken back; the rest stay. With receiving off, other businesses cannot find you by username or GSTIN.</span>
   </fieldset>
  </section>
  <section class={card}>
   {@render head('How others find you')}
   <p class="rounded-md bg-muted px-3 py-2">Others find you by {store.user?.username?`the username ${store.user.username}`:'a username'}{c.gstin?` or the GSTIN ${c.gstin}`:''}.{store.user?.username?'':' Set yours under Your account.'}</p>
  </section>
  {@render settingsSave('these settings','aes')}
 </Tabs.Content>

 <Tabs.Content value="racks" class="grid min-w-0 gap-4">
  {@render top('Racks','How racks warn and tidy themselves.')}
  <fieldset class="grid min-w-0 gap-4" disabled={!canEdit||setBusy}>
   <section class={card}>
    {@render head('Low rack alert','When a rack’s weight falls to this weight or less, the app asks whether to fill the rack or remove it. Low racks show at the top of every page and first in the rack list, and an email goes to the addresses under Notifications.')}
    <label class="grid max-w-56 gap-1.5"><span class="label">Default low weight (g), blank for no alert</span><Input type="number" min="0" step="0.001" bind:value={rackLow} placeholder="500"/></label>
    <span class="label">A rack with its own low weight, set on its form, uses that one instead.</span>
   </section>
   <section class={card}>
    {@render head('Rack auto-remove','Takes small lines nobody uses off the racks. Only the rack changes: the product keeps its stock, and you can place the weight on a rack again.')}
    <label class="flex items-center gap-2"><input type="checkbox" bind:checked={rackClear}/>Remove small, unused lines from racks automatically</label>
    <label class="grid max-w-56 gap-1.5"><span class="label">Weight of the rack line: at or under (g)</span><Input type="number" min="0.001" step="0.001" disabled={!rackClear} bind:value={rackGrams} placeholder="300"/></label>
    <div class="grid gap-1.5"><span class="label">Not used for</span>
     <div class="flex flex-wrap items-center gap-2" role="radiogroup" aria-label="Not used for">{#each rackTimes as [value,label]}<label class="choice"><input type="radio" class="sr-only" {value} disabled={!rackClear} bind:group={rackTime}/>{label}</label>{/each}{#if rackTime==='days'}<Input class="w-24" type="number" min="1" max="3650" step="1" aria-label="Number of days" disabled={!rackClear} bind:value={rackDays}/>{/if}</div>
    </div>
    {#if rackClear}<p class="rounded-md bg-muted px-3 py-2">A rack line of {rackGrams?grams(Math.round(rackGrams*1000)):'the weight above'} or less comes off its rack when its weight has not changed and no issued bill has that product at that touch for {rackWait}.</p>{/if}
    <span class="label">Saving applies this at once, then it is checked every hour. Each removal is in the activity log.</span>
   </section>
  </fieldset>
  {@render settingsSave('rack settings','racks')}
 </Tabs.Content>

 <Tabs.Content value="printing" class="grid min-w-0 gap-4">
  {@render top('Printing','Invoices, estimates, orders, payments, statements and their PDFs follow these settings, for everyone in the business. Preview shows a sample invoice with what is on screen, saved or not.')}
  <fieldset class="grid min-w-0 gap-4" disabled={!canEdit||printBusy}>
   <section class={card}>
    {@render head('Paper and layout','The sheet, how many copies share it, the room around the edges and the size of the text.')}
    <div class="grid gap-4 sm:grid-cols-2">
     <label class="grid gap-1.5"><span class="label">Page size</span><select class="select" bind:value={ps.pageSize}>{#each pageSizes as s}<option value={s}>{s}{s==='A4'?' (210 × 297 mm)':s==='A5'?' (148 × 210 mm)':s==='Letter'?' (8.5 × 11 in)':' (8.5 × 14 in)'}</option>{/each}</select></label>
     <div class="grid gap-1.5"><span class="label">Copies on one page</span><div class="flex flex-wrap gap-2" role="radiogroup" aria-label="Copies on one page">{#each [[1,'One a page'],[2,'Two side by side (landscape)']] as [n,label]}<label class="choice"><input type="radio" class="sr-only" value={n} bind:group={ps.perPage}/>{label}</label>{/each}</div></div>
     <div class="grid gap-1.5"><span class="label">Margins</span><div class="flex flex-wrap gap-2" role="radiogroup" aria-label="Margins">{#each [['narrow','Narrow'],['','Normal'],['wide','Wide']] as [value,label] (value)}<label class="choice"><input type="radio" class="sr-only" {value} bind:group={ps.margin}/>{label}</label>{/each}</div></div>
     <div class="grid gap-1.5"><span class="label">Text size</span><div class="flex flex-wrap gap-2" role="radiogroup" aria-label="Text size">{#each [['small','Small'],['','Normal'],['large','Large']] as [value,label] (value)}<label class="choice"><input type="radio" class="sr-only" {value} bind:group={ps.textSize}/>{label}</label>{/each}</div></div>
    </div>
   </section>
   <div class="grid min-w-0 gap-4 lg:grid-cols-2">
    <section class={card}>
     {@render head('Copies','Which copies print, each marked at the top. Statements and vouchers print once.')}
     <div class="flex flex-wrap gap-4">{#each copyNames as name}<label class="flex items-center gap-2"><input type="checkbox" checked={ps.copies.includes(name)} onchange={e=>ps.copies=toggle(ps.copies,name,e.currentTarget.checked)}/>{name}</label>{/each}</div>
    </section>
    <section class={card}>
     {@render head('Colour','The document’s title, the rule under the header and the table heads.')}
     <div class="flex flex-wrap gap-2" role="radiogroup" aria-label="Print colour">{#each accents as [value,a] (value)}<label class="choice"><input type="radio" class="sr-only" {value} bind:group={ps.accent}/><span class="size-3.5 rounded-full border" style={`background: rgb(${a.rgb.join(',')})`}></span>{a.label}</label>{/each}</div>
    </section>
   </div>
   <section class={card}>
    {@render head('Details to show','What each printout carries about the business, the party and the document.')}
    <div class="grid gap-4 md:grid-cols-3">{#each printParts as [group,parts]}<div class="grid content-start gap-2 rounded-md border p-3"><span class="font-medium">{group}</span>{#each parts as [key,label]}<label class="flex items-center gap-2"><input type="checkbox" checked={ps.show.includes(key)} onchange={e=>ps.show=toggle(ps.show,key,e.currentTarget.checked)}/>{label}</label>{/each}</div>{/each}</div>
   </section>
   <div class="grid min-w-0 gap-4 lg:grid-cols-2">
    <section class={card}>
     {@render head('Logo','Printed at the top left of invoices, estimates, orders, payments and statements, beside the business name. A logo on white or a transparent background looks best.')}
     <div class="grid h-24 w-48 place-items-center rounded-md border bg-white">{#if ps.logoImage}<img src={imageSrc(ps.logoImage)} alt="Business logo" class="max-h-20 max-w-44 object-contain"/>{:else}<span class="label">No logo</span>{/if}</div>
     <div class="flex flex-wrap gap-2"><label class="inline-flex cursor-pointer items-center gap-2 rounded-md border px-3 py-1.5 text-sm hover:bg-muted"><input type="file" accept="image/*" class="sr-only" onchange={uploadLogo}/>{ps.logoImage?'Change logo':'Upload logo'}</label>{#if ps.logoImage}<Button variant="ghost" onclick={()=>ps.logoImage=''}>Remove</Button>{/if}</div>
    </section>
    <section class={card}>
     {@render head('Authorised signature','A photo or scan of the signature (or stamp) on white, or sign on the pad with a finger, pen or mouse. Without one, printouts leave a line to sign on.')}
     <div class="grid h-24 w-48 place-items-center rounded-md border bg-white">{#if ps.signImage}<img src={imageSrc(ps.signImage)} alt="Authorised signature" class="max-h-20 max-w-44 object-contain"/>{:else}<span class="label">No signature image</span>{/if}</div>
     <label class="grid gap-1.5"><span class="label">Signature label</span><Input bind:value={ps.signLabel} maxlength={60} placeholder="Authorised Signatory"/></label>
     <div class="flex flex-wrap gap-2"><label class="inline-flex cursor-pointer items-center gap-2 rounded-md border px-3 py-1.5 text-sm hover:bg-muted"><input type="file" accept="image/*" class="sr-only" onchange={uploadSign}/>{ps.signImage?'Change signature':'Upload signature'}</label><Button variant="outline" onclick={()=>padOpen=!padOpen}>{padOpen?'Close signature pad':'Draw signature'}</Button>{#if ps.signImage}<Button variant="ghost" onclick={()=>ps.signImage=''}>Remove</Button>{/if}</div>
    </section>
   </div>
   {#if padOpen}<SignaturePad save={drawnSign} cancel={()=>padOpen=false}/>{/if}
   <section class={card}>
    {@render head('Bank account and UPI','Printed as Pay to on sales bills, retail bills, estimates and orders. With a UPI ID and “UPI QR code to pay what is due” ticked under Details to show, a bill also prints a QR code that pays its balance in any UPI app.')}
    <div class="grid gap-3 sm:grid-cols-2">
     <label class="grid gap-1.5"><span class="label">Bank</span><Input bind:value={ps.bank.name} maxlength={80} placeholder="State Bank of India"/></label>
     <label class="grid gap-1.5"><span class="label">Account name</span><Input bind:value={ps.bank.holder} maxlength={100} placeholder={c.name}/></label>
     <label class="grid gap-1.5"><span class="label">Account number</span><Input bind:value={ps.bank.account} inputmode="numeric" maxlength={24}/></label>
     <label class="grid gap-1.5"><span class="label">IFSC</span><Input bind:value={ps.bank.ifsc} maxlength={11} oninput={upper} placeholder="SBIN0001234"/></label>
     <label class="grid gap-1.5"><span class="label">Branch</span><Input bind:value={ps.bank.branch} maxlength={80}/></label>
     <label class="grid gap-1.5"><span class="label">UPI ID</span><Input bind:value={ps.upi} maxlength={130} autocapitalize="none" placeholder="shop@okaxis"/></label>
    </div>
   </section>
   <section class={card}>
    {@render head('Terms and footer','Terms print under the totals of sales bills, retail bills, estimates and orders; the footer line prints at the foot of every page of every document.')}
    <label class="grid gap-1.5"><span class="label">Terms and conditions (up to 16 lines)</span><Textarea bind:value={ps.terms} maxlength={1500} rows={4} placeholder={'Goods once sold will not be taken back.\nSubject to local jurisdiction.'}/></label>
    <label class="grid gap-1.5"><span class="label">Footer line</span><Input bind:value={ps.footer} maxlength={150} placeholder="Thank you for your business"/></label>
   </section>
  </fieldset>
  {#if printError}<p class="text-destructive" role="alert">{printError}</p>{/if}
  <div class="flex flex-wrap gap-2">{#if canEdit}<Button class="max-sm:w-full" onclick={savePrint} disabled={printBusy}><Save data-icon="inline-start"/>{printBusy?'Saving…':'Save print settings'}</Button>{/if}<Button variant="outline" class="max-sm:w-full" onclick={preview} disabled={previewing}><Eye data-icon="inline-start"/>{previewing?'Making the preview…':'Preview a sample invoice'}</Button>{#if !canEdit}{@render onlyAdmins('print settings')}{/if}</div>
 </Tabs.Content>

 <Tabs.Content value="labels" class="grid min-w-0 gap-4">
  {@render top('Label printing','Labels print one per page at these sizes, saved for this computer and its label printer.')}
  {@render labelFields('rack','Rack labels','From 90 × 130 mm up, the label also lists what is on the rack. Smaller labels hold the QR code and the rack name side by side, or one above the other on a tall label, with the name as large as it fits.')}
  {@render labelFields('product','Product labels','The QR code, product name, code, metal and stock.')}
 </Tabs.Content>

 <Tabs.Content value="account" class="grid min-w-0 gap-4">
  {#if store.user}
   {@render top('Your account','Your own sign-in, for every company of the account.')}
   <section class={card}>
    {@render head('Signed in as')}
    <dl class="facts"><div><dt>Name</dt><dd>{store.user.name}</dd></div><div><dt>Email</dt><dd>{store.user.email}</dd></div><div><dt>Role</dt><dd class="capitalize">{store.user.role}</dd></div><div><dt>Username</dt><dd>{store.user.username||'Not set yet'}</dd></div></dl>
    <Button variant="outline" class="justify-self-start" onclick={logout}><LogOut data-icon="inline-start"/>Log out</Button>
   </section>
   {#if !store.user.username}<section class={card}>
    {@render head('Username','Sign in with it, and other businesses find you by it. It cannot change later, and only one account can hold it.')}
    <form class="grid max-w-sm gap-2" onsubmit={saveUsername}>
     <Input bind:value={username} aria-label="Username" required pattern={patterns.username} minlength={3} maxlength={30} autocapitalize="none" autocomplete="username" placeholder="ramesh.patel" title="3–30 letters, numbers, dots, hyphens or underscores"/>
     {#if nameError}<p class="text-destructive" role="alert">{nameError}</p>{/if}
     <Button type="submit" class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" disabled={nameBusy}><Save data-icon="inline-start"/>{nameBusy?'Saving…':'Save username'}</Button>
    </form>
   </section>{/if}
   <section class={card}>
    {@render head('Change password','This signs out your other devices, so anyone using your old password is out too; this one stays signed in. If someone else chose your first password, change it now. Once you have a main device (see Devices and safety), change it there.')}
    <form class="grid max-w-sm gap-2" onsubmit={changePassword}>
     <label class="grid gap-1.5"><span class="label">Current password</span><Input bind:value={pass.current} type="password" required maxlength={72} autocomplete="current-password"/></label>
     <label class="grid gap-1.5"><span class="label">New password (8–72 characters)</span><Input bind:value={pass.next} type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
     <label class="grid gap-1.5"><span class="label">New password again</span><Input bind:value={pass.again} type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
     {#if passError}<p class="text-destructive" role="alert">{passError}</p>{/if}
     <Button type="submit" variant="outline" class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" disabled={passBusy}><Save data-icon="inline-start"/>{passBusy?'Saving…':'Change password'}</Button>
    </form>
   </section>
   <section class={cn(card,'border-destructive/40')}>
    <div class="grid gap-0.5"><h3 class="text-destructive font-semibold">Delete account</h3>
     <p class="label">{store.user.role==='owner'?(store.firms.length>1?`Your account runs ${store.firms.length} companies (${store.firms.map(f=>f.name).join(', ')}): deleting it deletes every one of them with every record, file, backup and team account.`:`Your account is ${store.company.name}: deleting it deletes the business with every record, file, backup and team account.`):'Only your own account is deleted; the business and its data stay.'} It takes your password and a code sent to {store.user.email}. The account is then locked for 15 days and every device is signed out; to keep it, sign in before then and tick Keep my account. After 15 days it is deleted for good.</p></div>
    {#if store.user.root}<p class="font-medium">This is the root account of AnnexPrime, the only one this server will ever have, so it cannot be deleted.</p>
    {:else if !del.open}<Button type="button" variant="outline" class="text-destructive justify-self-start" onclick={()=>del.open=true}><Trash2 data-icon="inline-start"/>Delete my account…</Button>
    {:else}<form class="grid max-w-xl gap-2" onsubmit={deleteStep}>
     <label class="grid gap-1.5"><span class="label">Step 1: your password</span><Input bind:value={del.password} type="password" required maxlength={72} autocomplete="current-password" disabled={del.sent}/></label>
     {#if del.sent}<label class="grid gap-1.5"><span class="label">Step 2: the 6-digit code emailed to {store.user.email}</span><Input bind:value={del.code} required inputmode="numeric" pattern={"[0-9]{6}"} maxlength={6} autocomplete="one-time-code"/></label>{/if}
     {#if del.error}<p class="text-destructive" role="alert">{del.error}</p>{/if}
     <div class="flex flex-wrap gap-2"><Button type="submit" variant="destructive" disabled={del.busy}>{del.busy?'Please wait…':del.sent?'Delete my account in 15 days':'Email me a code'}</Button><Button type="button" variant="outline" onclick={()=>del={password:'',code:'',sent:false,busy:false,error:'',open:false}}>Cancel</Button></div>
    </form>{/if}
   </section>
  {/if}
 </Tabs.Content>

 <Tabs.Content value="devices" class="grid min-w-0 gap-4">
  {@render top('Devices and safety','Where your account is signed in, the M-Pins kept on each device, and how sign-ins to it are checked.')}
  <section class={card}><Devices {store} {logout}/></section>
  <section class={card}><SignInSafety {store}/></section>
 </Tabs.Content>
 </div>
</Tabs.Root>
