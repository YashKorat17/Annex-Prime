<script lang="ts">
 import { Tabs } from 'bits-ui';
 import { ArrowLeft, Building, Check, ChevronRight, KeyRound, LockKeyhole, LogOut, Plus, Printer, Save, Trash2 } from '@lucide/svelte';
 import { cn } from '$lib/utils';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { route, go } from '$lib/router.svelte';
 import { settingsTabsFor } from '$lib/menu';
 import { blankRecord, businessTypes, maxFirms, grams, imageSrc, printOf, pageSizes, copyNames, printParts, imitationMetals, metalName, metalStock, fineOf, type ERPRecord, type LabelSize, type Metal, type MetalSetting } from '$lib/types';
 import { patterns, upper, validPhone, validGSTIN, validEmail, title, titleWords } from '$lib/validate';
 import { labelPresets, marginFor, getLabelSize, setLabelSize, printLabels, printRackSheets, type LabelUse } from '$lib/labels';
 import Devices from './Devices.svelte';
 import SignaturePad from './SignaturePad.svelte';
 let {store, canEdit, logout}:{store:WorkspaceStore;canEdit:boolean;logout:()=>void}=$props();
 // The open tab is in the address (/settings?tab=printing), so it survives a reload and can be linked.
 let tabs=$derived(settingsTabsFor(store.user));
 let tab=$derived(tabs.some(([v])=>v===route.query.get('tab'))?route.query.get('tab')!:'business');
 // Phones (below md): /settings lists the sections like a phone's own settings, and a section opens on its own page with a way back.
 // Wide screens keep the menu on the left beside the open section.
 let chosen=$derived(tabs.some(([v])=>v===route.query.get('tab')));
 // From the list a section opens as a new page (Back returns to the list); between sections it replaces the address.
 function open(v:string){go(`/settings?tab=${v}`,chosen);if(!chosen)scrollTo({top:0})}
 let tabLabel=$derived(tabs.find(([v])=>v===tab)?.[1]??'Settings');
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
 // Companies (owner only): register another company on this account; each has its own GSTIN, details, settings, team and books,
 // and its own password (the registered company's is the account's) and M-Pin on each device.
 let firmBusy=$state(false);let firmError=$state('');
 async function switchTo(id:string){try{await store.switchFirm(id)}catch(err){toast.error((err as Error).message)}}
 async function register(e:SubmitEvent){e.preventDefault();firmError='';const form=e.currentTarget as HTMLFormElement;const {confirm:again,...f}=Object.fromEntries(new FormData(form)) as Record<string,string>;
  if(!validPhone(f.phone)){firmError='Enter a valid phone number: 7–15 digits.';return}
  if(!validGSTIN(f.gstin)){firmError='GSTIN must be 15 characters, like 24ABCDE1234F1Z5.';return}
  if(f.password!==again){firmError='The two passwords do not match.';return}
  firmBusy=true;try{const reply=await store.addFirm({...f,password:f.password});for(const n of ['name','gstin','pan','password','confirm'])(form.elements.namedItem(n) as HTMLInputElement).value='';toast.success(reply.message,{action:{label:'Switch to it',onClick:()=>void switchTo(reply.data.id)}})}catch(err){firmError=(err as Error).message}finally{firmBusy=false}}
 // A firm's own password, set or changed with the account's password; its M-Pins on other devices go with the old one.
 let firmPass=$state({id:'',current:'',next:'',again:'',busy:false,error:''});
 const passFor=(id:string)=>{firmPass={id:firmPass.id===id?'':id,current:'',next:'',again:'',busy:false,error:''}};
 async function saveFirmPassword(e:SubmitEvent){e.preventDefault();firmPass.error='';if(firmPass.next!==firmPass.again){firmPass.error='The two new passwords do not match.';return}
  firmPass.busy=true;try{toast.success((await store.setFirmPassword(firmPass.id,firmPass.next,firmPass.current)).message);passFor('')}catch(err){firmPass.error=(err as Error).message}finally{firmPass.busy=false}}
 // Print settings belong to the company: everyone's printouts and PDFs follow them.
 let ps=$state((()=>printOf(store.company))());let printBusy=$state(false);let printError=$state('');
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
 async function savePrint(){if(!ps.copies.length){printError='Choose at least one copy to print.';return}printBusy=true;printError='';try{toast.success((await store.updatePrint({...ps,copies:copyNames.filter(x=>ps.copies.includes(x))})).message)}catch(err){printError=(err as Error).message}finally{printBusy=false}}
 async function saveSettings(){setError='';const emails=mailTo.split(',').map(x=>x.trim()).filter(Boolean);
  if(emails.some(x=>!validEmail(x))||emails.length>5){setError='Enter up to 5 valid email addresses, separated by commas.';return}
  const days=rackTime==='days';if(rackClear&&(!((rackGrams||0)>=0.001)||(days&&!(Number.isInteger(rackDays)&&rackDays!>=1&&rackDays!<=3650)))){setError='Enter a weight above zero and, for days, 1 to 3650.';return}
  if((rackLow||0)<0){setError='Enter a low rack weight of zero or more.';return}
  const metals=metalRows.map(m=>({...m,name:titleWords(m.name)}));
  if(!metals.length){setError='Keep at least one metal.';return}
  if(metals.some(m=>!metalName.test(m.name))){setError='A metal is named in 2–30 letters, digits, spaces or hyphens, starting with a letter.';return}
  if(new Set(metals.map(m=>m.name.toLowerCase())).size!==metals.length){setError='Two metals have the same name.';return}
  // A removed metal the app opened in gives way to the first one left.
  const metal=mode==='both'?(metals.some(m=>m.name===opensIn)?opensIn:metals[0].name):mode;if(!metals.some(m=>m.name===metal)){setError='Choose the metal the app opens in from the list.';return}
  setBusy=true;try{toast.success((await store.updateSettings({metal,oneMetal:mode!=='both',weightDecimals:metals[0].decimals,metals,lowStockMail:lowMail,mailTo:emails,rackClear,rackClearMg:Math.round((rackGrams||0)*1000),rackClearAfter:days?rackDays||30:Number(rackTime),rackClearUnit:days?'days':'months',rackLowMg:Math.round((rackLow||0)*1000),aesSendOff:!aesSend,aesReceiveOff:!aesReceive})).message)}catch(err){setError=(err as Error).message}finally{setBusy=false}}
 async function save(e:SubmitEvent){e.preventDefault();error='';const f=Object.fromEntries(new FormData(e.currentTarget as HTMLFormElement)) as Record<string,string>;
  if(!validPhone(f.phone)){error='Enter a valid business phone number: 7–15 digits.';return}
  if(!validGSTIN(f.gstin)){error='GSTIN must be 15 characters, like 24ABCDE1234F1Z5.';return}
  busy=true;try{toast.success((await store.updateCompany({...c,...f})).message)}catch(err){error=(err as Error).message}finally{busy=false}}
</script>
{#snippet onlyAdmins(what:string)}<p class="label">Only the owner and administrators can change {what}.</p>{/snippet}
{#snippet labelFields(use:LabelUse,heading:string,note:string)}{@const s=labelSizes[use]}<section class="grid gap-4 sm:grid-cols-4">
 <div class="sm:col-span-4"><h3 class="font-medium">{heading}</h3><p class="label">{note}</p></div>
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

 <Tabs.Content value="business" class="min-w-0 rounded-lg border p-4 sm:p-5">
  <h2 class="font-semibold">Business details</h2><p class="label mb-4">Printed on statements and record printouts. Company ID: <strong>{c.slug}</strong> · Fine in metal stock: {store.settings.metals.map(m=>`${m.name} ${grams(metalStock(c,m.name))}`).join(' · ')}</p>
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
 </Tabs.Content>

 <Tabs.Content value="companies" class="grid min-w-0 gap-5 rounded-lg border p-4 sm:p-5">
  <div><h2 class="font-semibold">Companies</h2><p class="label">Your account runs up to {maxFirms} companies, each with its own GSTIN, business details, logo, settings, team and books, and its own password and M-Pin. Signing in with a company's password opens that company; signing in again starts in the company you were last working in. Switch company from the top of the sidebar: one you have not opened since signing in asks for its password or M-Pin.</p></div>
  <ul class="grid gap-2">{#each store.firms as f (f.id)}<li class="grid gap-3 rounded-md border px-3 py-2">
   <div class="flex flex-wrap items-center gap-3"><Building class="text-muted-foreground size-5 shrink-0"/><div class="min-w-0 flex-1"><div class="truncate font-medium">{f.name}{f.main?' · registered first':''}</div><div class="label truncate">{[f.gstin||'No GSTIN',f.city,f.main?'Opens with your account’s password':f.ownPassword?'Has its own password':'Opens with your account’s password until you give it its own',f.pin?'M-Pin on this device':''].filter(Boolean).join(' · ')}</div></div>
    {#if !f.main}<Button size="sm" variant="ghost" aria-expanded={firmPass.id===f.id} onclick={()=>passFor(f.id)}><KeyRound data-icon="inline-start"/>{f.ownPassword?'Change password':'Set password'}</Button>{/if}
    {#if f.id===c.id}<span class="label inline-flex items-center gap-1"><Check class="size-4"/>Working here</span>{:else}<Button size="sm" variant="outline" onclick={()=>switchTo(f.id)}>{#if !f.open}<LockKeyhole data-icon="inline-start"/>{/if}Switch</Button>{/if}</div>
   {#if firmPass.id===f.id}<form class="grid gap-3 border-t pt-3 sm:grid-cols-3" onsubmit={saveFirmPassword}>
    <label class="grid gap-1.5"><span class="label">Your account’s password</span><Input type="password" bind:value={firmPass.current} required maxlength={72} autocomplete="current-password"/></label>
    <label class="grid gap-1.5"><span class="label">New password of {f.name}</span><Input type="password" bind:value={firmPass.next} required minlength={8} maxlength={72} autocomplete="new-password"/></label>
    <label class="grid gap-1.5"><span class="label">Confirm it</span><Input type="password" bind:value={firmPass.again} required minlength={8} maxlength={72} autocomplete="new-password"/></label>
    <p class="label sm:col-span-3">Your other devices then need the new password to open {f.name}; its M-Pins on them are removed, and a device working in it is signed out.</p>
    {#if firmPass.error}<p class="text-destructive sm:col-span-3" role="alert">{firmPass.error}</p>{/if}
    <div class="flex gap-2 sm:col-span-3"><Button type="submit" disabled={firmPass.busy}>{firmPass.busy?'Saving…':'Save password'}</Button><Button type="button" variant="ghost" onclick={()=>passFor('')}>Cancel</Button></div>
   </form>{/if}
  </li>{/each}</ul>
  {#if store.firms.length<maxFirms}<form class="grid gap-4 border-t pt-4" onsubmit={register}>
   <div><h3 class="font-medium">Register another company</h3><p class="label">It starts empty with the default settings; switch to it to add its logo, settings, team and records. Sign in with its password (and your email or username) to open it alone.</p></div>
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
    <label class="grid gap-1.5"><span class="label">Company password (8–72 characters, its own)</span><Input name="password" type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
    <label class="grid gap-1.5"><span class="label">Confirm company password</span><Input name="confirm" type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
   </fieldset>
   {#if firmError}<p class="text-destructive" role="alert">{firmError}</p>{/if}
   <Button type="submit" class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" disabled={firmBusy}><Plus data-icon="inline-start"/>{firmBusy?'Registering…':'Register company'}</Button>
  </form>{:else}<p class="label border-t pt-4">Your account runs {maxFirms} companies, the most it can.</p>{/if}
 </Tabs.Content>

 <Tabs.Content value="working" class="grid min-w-0 gap-5 rounded-lg border p-4 sm:p-5">
  <div><h2 class="font-semibold">Metal and weights</h2><p class="label">For everyone in the business.</p></div>
  <fieldset class="grid gap-5" disabled={!canEdit||setBusy}>
   <div class="grid gap-2"><div><span class="font-medium">Metals</span><p class="label">Add precious metals, or imitation ones such as Brass. Each metal is kept apart: its own products, racks, bills, payments, customer balances and metal stock, and nothing of one metal shows in another; a new metal starts empty. An imitation metal has no touch: no fine, no stock per touch and no stock groups; its stock and racks hold weight and pieces. Any metal, Gold and Silver too, can be removed while nothing holds it; one in use cannot be renamed, removed or change type. At least one metal stays.</p></div>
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
   </div>
   <div class="grid gap-1.5"><span class="label">The business works in</span>
    <div class="flex flex-wrap gap-2" role="radiogroup" aria-label="The business works in">{#each [['both','All these metals'],...metalNames.map(n=>[n,`${n} only`])] as [value,label] (value)}<label class="choice"><input type="radio" class="sr-only" {value} bind:group={mode}/>{label}</label>{/each}</div>
    <span class="label">{mode==='both'?'The metal switch in the header changes the metal for that browser tab.':`The app always works in ${mode.toLowerCase()}, without the metal switch.`}</span>
   </div>
   {#if mode==='both'}<div class="grid gap-1.5"><span class="label">The app opens in</span>
    <div class="flex flex-wrap gap-2" role="radiogroup" aria-label="The app opens in">{#each metalNames as m (m)}<label class="choice"><input type="radio" class="sr-only" value={m} bind:group={opensIn}/><span class={['metal-dot',m.toLowerCase()]}></span>{m}</label>{/each}</div>
   </div>{/if}
   <div class="grid gap-2"><div><span class="font-medium">Default rates for profit</span><p class="label">Statistics works out this financial year's profit from each product's sale and purchase rates and wastages: fine from sale wastage − purchase wastage, the amount from sale rate − purchase rate, on the net weight sold. A product without a rate or wastage of its own uses its metal's here.</p></div>
    <div class="overflow-x-auto rounded-md border px-2"><table class="data-table w-full"><thead><tr><th>Metal</th>{#each profitKeys as [,label] (label)}<th>{label}</th>{/each}</tr></thead><tbody>
     {#each metalRows as m,i (i)}<tr><td class="font-medium whitespace-nowrap">{m.name||'New metal'}</td>
      {#each profitKeys as [key,label] (key)}<td>{#if m.type==='imitation'&&key.endsWith('Bps')}<span class="label">No touch</span>{:else}<Input class="min-w-24" type="number" min="0" max={key.endsWith('Bps')?100:undefined} step="0.01" inputmode="decimal" aria-label={`${m.name}: ${label}`} placeholder="0" value={m[key]?m[key]!/100:undefined} onchange={e=>m[key]=Math.round(Number(e.currentTarget.value||0)*100)}/>{/if}</td>{/each}
     </tr>{/each}
    </tbody></table></div>
   </div>
  </fieldset>
  {#if setError&&tab==='working'}<p class="text-destructive" role="alert">{setError}</p>{/if}
  {#if canEdit}<Button class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" onclick={saveSettings} disabled={setBusy}><Save data-icon="inline-start"/>{setBusy?'Saving…':'Save'}</Button>{:else}{@render onlyAdmins('these settings')}{/if}
 </Tabs.Content>

 <Tabs.Content value="notifications" class="grid min-w-0 gap-5 rounded-lg border p-4 sm:p-5">
  <div><h2 class="font-semibold">Notifications</h2><p class="label">Emails go out as soon as a sale, stock adjustment or rack change leaves a product at or under its minimum stock (the product's own, or one of its stock groups'), or a rack at or under its low weight. Each one is emailed once each time it goes low.</p></div>
  <fieldset class="grid gap-4" disabled={!canEdit||setBusy}>
   <label class="flex items-center gap-2"><input type="checkbox" bind:checked={lowMail}/>Email when stock or a rack is low</label>
   <label class="grid gap-1.5"><span class="label">Send to (up to 5, separated by commas; blank sends to the business email{c.email?`, ${c.email}`:''})</span><Input type="text" inputmode="email" maxlength={1300} disabled={!lowMail} bind:value={mailTo} placeholder={c.email||'owner@example.com'}/></label>
  </fieldset>
  {#if setError&&tab==='notifications'}<p class="text-destructive" role="alert">{setError}</p>{/if}
  {#if canEdit}<Button class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" onclick={saveSettings} disabled={setBusy}><Save data-icon="inline-start"/>{setBusy?'Saving…':'Save'}</Button>{:else}{@render onlyAdmins('notifications')}{/if}
 </Tabs.Content>

 <Tabs.Content value="aes" class="grid min-w-0 gap-5 rounded-lg border p-4 sm:p-5">
  <div><h2 class="font-semibold">Annex Ecosystem</h2><p class="label">An invoice you save for a customer who is on AnnexPrime reaches them under AES invoices with a notification and an email to the addresses under Notifications. A customer with a username, or added with Find, gets theirs at once. A customer who only has a GSTIN gets theirs after you confirm the business under AES invoices, because a GSTIN is not proved. Invoices others made for you show there too, also those made before you joined, the same way.</p></div>
  <fieldset class="grid gap-4" disabled={!canEdit||setBusy}>
   <label class="flex items-center gap-2"><input type="checkbox" bind:checked={aesSend}/>Send my invoices to customers on AnnexPrime</label>
   <label class="flex items-center gap-2"><input type="checkbox" bind:checked={aesReceive}/>Receive invoices from businesses on AnnexPrime</label>
   <span class="label">Turning one off stops new invoices, and those you edit while it is off are taken back; the rest stay. With receiving off, other businesses cannot find you by username or GSTIN.</span>
   <p class="rounded-md bg-muted px-3 py-2">Others find you by {store.user?.username?`the username ${store.user.username}`:'a username'}{c.gstin?` or the GSTIN ${c.gstin}`:''}.{store.user?.username?'':' Set yours under Your account.'}</p>
  </fieldset>
  {#if setError&&tab==='aes'}<p class="text-destructive" role="alert">{setError}</p>{/if}
  {#if canEdit}<Button class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" onclick={saveSettings} disabled={setBusy}><Save data-icon="inline-start"/>{setBusy?'Saving…':'Save'}</Button>{:else}{@render onlyAdmins('these settings')}{/if}
 </Tabs.Content>

 <Tabs.Content value="racks" class="grid min-w-0 gap-5 rounded-lg border p-4 sm:p-5">
  <div><h2 class="font-semibold">Low rack alert</h2><p class="label">When a rack's weight falls to this weight or less, the app asks whether to fill the rack or remove it. Low racks show at the top of every page and first in the rack list, and an email goes to the addresses under Notifications.</p></div>
  <fieldset class="grid gap-4" disabled={!canEdit||setBusy}>
   <label class="grid max-w-56 gap-1.5"><span class="label">Default low weight (g), blank for no alert</span><Input type="number" min="0" step="0.001" bind:value={rackLow} placeholder="500"/></label>
   <span class="label">A rack with its own low weight, set on its form, uses that one instead.</span>
  </fieldset>
  <div class="border-t pt-5"><h2 class="font-semibold">Rack auto-remove</h2><p class="label">Takes small lines nobody uses off the racks. Only the rack changes: the product keeps its stock, and you can place the weight on a rack again.</p></div>
  <fieldset class="grid gap-4" disabled={!canEdit||setBusy}>
   <label class="flex items-center gap-2"><input type="checkbox" bind:checked={rackClear}/>Remove small, unused lines from racks automatically</label>
   <label class="grid max-w-56 gap-1.5"><span class="label">Weight of the rack line: at or under (g)</span><Input type="number" min="0.001" step="0.001" disabled={!rackClear} bind:value={rackGrams} placeholder="300"/></label>
   <div class="grid gap-1.5"><span class="label">Not used for</span>
    <div class="flex flex-wrap items-center gap-2" role="radiogroup" aria-label="Not used for">{#each rackTimes as [value,label]}<label class="choice"><input type="radio" class="sr-only" {value} disabled={!rackClear} bind:group={rackTime}/>{label}</label>{/each}{#if rackTime==='days'}<Input class="w-24" type="number" min="1" max="3650" step="1" aria-label="Number of days" disabled={!rackClear} bind:value={rackDays}/>{/if}</div>
   </div>
   {#if rackClear}<p class="rounded-md bg-muted px-3 py-2">A rack line of {rackGrams?grams(Math.round(rackGrams*1000)):'the weight above'} or less comes off its rack when its weight has not changed and no issued bill has that product at that touch for {rackWait}.</p>{/if}
   <span class="label">Saving applies this at once, then it is checked every hour. Each removal is in the activity log.</span>
  </fieldset>
  {#if setError&&tab==='racks'}<p class="text-destructive" role="alert">{setError}</p>{/if}
  {#if canEdit}<Button class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" onclick={saveSettings} disabled={setBusy}><Save data-icon="inline-start"/>{setBusy?'Saving…':'Save'}</Button>{:else}{@render onlyAdmins('rack settings')}{/if}
 </Tabs.Content>

 <Tabs.Content value="printing" class="min-w-0 rounded-lg border p-4 sm:p-5"><h2 class="font-semibold">Printing</h2><p class="label mb-4">Invoices, estimates, orders, payments, statements and their PDFs follow these settings, for everyone in the business.</p>
  <fieldset class="grid gap-5" disabled={!canEdit||printBusy}>
   <div class="grid gap-4 sm:grid-cols-2">
    <label class="grid gap-1.5"><span class="label">Page size</span><select class="select" bind:value={ps.pageSize}>{#each pageSizes as s}<option value={s}>{s}{s==='A4'?' (210 × 297 mm)':s==='A5'?' (148 × 210 mm)':s==='Letter'?' (8.5 × 11 in)':' (8.5 × 14 in)'}</option>{/each}</select></label>
    <div class="grid gap-1.5"><span class="label">Copies on one page</span><div class="flex flex-wrap gap-2" role="radiogroup" aria-label="Copies on one page">{#each [[1,'One copy a page'],[2,'Two copies a page, side by side (landscape)']] as [n,label]}<label class="choice"><input type="radio" class="sr-only" value={n} bind:group={ps.perPage}/>{label}</label>{/each}</div></div>
   </div>
   <div class="grid gap-1.5"><span class="label">Copies to print, each marked at the top</span><div class="flex flex-wrap gap-4">{#each copyNames as name}<label class="flex items-center gap-2"><input type="checkbox" checked={ps.copies.includes(name)} onchange={e=>ps.copies=toggle(ps.copies,name,e.currentTarget.checked)}/>{name}</label>{/each}</div></div>
   {#each printParts as [group,parts]}<div class="grid gap-1.5"><span class="label">{group} details to show</span><div class="grid gap-2 sm:grid-cols-3">{#each parts as [key,label]}<label class="flex items-center gap-2"><input type="checkbox" checked={ps.show.includes(key)} onchange={e=>ps.show=toggle(ps.show,key,e.currentTarget.checked)}/>{label}</label>{/each}</div></div>{/each}
   <div class="grid gap-3 sm:grid-cols-[auto_1fr] sm:items-end">
    <div class="grid h-24 w-48 place-items-center rounded-md border bg-white">{#if ps.logoImage}<img src={imageSrc(ps.logoImage)} alt="Business logo" class="max-h-20 max-w-44 object-contain"/>{:else}<span class="label">No logo</span>{/if}</div>
    <div class="grid gap-2">
     <span class="font-medium">Logo</span>
     <div class="flex flex-wrap gap-2"><label class="inline-flex cursor-pointer items-center gap-2 rounded-md border px-3 py-1.5 text-sm hover:bg-muted"><input type="file" accept="image/*" class="sr-only" onchange={uploadLogo}/>{ps.logoImage?'Change logo':'Upload logo'}</label>{#if ps.logoImage}<Button variant="ghost" onclick={()=>ps.logoImage=''}>Remove</Button>{/if}</div>
     <span class="label">Printed at the top left of invoices, estimates, orders, payments and statements, beside the business name. A logo on white or a transparent background looks best.</span>
    </div>
   </div>
   <div class="grid gap-3 sm:grid-cols-[auto_1fr] sm:items-end">
    <div class="grid h-24 w-48 place-items-center rounded-md border bg-white">{#if ps.signImage}<img src={imageSrc(ps.signImage)} alt="Authorised signature" class="max-h-20 max-w-44 object-contain"/>{:else}<span class="label">No signature image</span>{/if}</div>
    <div class="grid gap-2">
     <label class="grid gap-1.5"><span class="label">Signature label</span><Input bind:value={ps.signLabel} maxlength={60} placeholder="Authorised Signatory"/></label>
     <div class="flex flex-wrap gap-2"><label class="inline-flex cursor-pointer items-center gap-2 rounded-md border px-3 py-1.5 text-sm hover:bg-muted"><input type="file" accept="image/*" class="sr-only" onchange={uploadSign}/>{ps.signImage?'Change signature':'Upload signature'}</label><Button variant="outline" onclick={()=>padOpen=!padOpen}>{padOpen?'Close signature pad':'Draw signature'}</Button>{#if ps.signImage}<Button variant="ghost" onclick={()=>ps.signImage=''}>Remove</Button>{/if}</div>
     <span class="label">A photo or scan of the signature (or stamp) on white, or sign on the pad with a finger, pen or mouse. Without one, printouts leave a line to sign on.</span>
    </div>
   </div>
   {#if padOpen}<SignaturePad save={drawnSign} cancel={()=>padOpen=false}/>{/if}
  </fieldset>
  {#if printError}<p class="mt-3 text-destructive" role="alert">{printError}</p>{/if}
  <div class="mt-4">{#if canEdit}<Button class="max-sm:w-full" onclick={savePrint} disabled={printBusy}><Save data-icon="inline-start"/>{printBusy?'Saving…':'Save print settings'}</Button>{:else}{@render onlyAdmins('print settings')}{/if}</div>
 </Tabs.Content>

 <Tabs.Content value="labels" class="grid min-w-0 gap-6 rounded-lg border p-4 sm:p-5"><div><h2 class="mb-1 font-semibold">Label printing</h2><p class="label">Labels print one per page at these sizes, saved for this computer and its label printer.</p></div>
  {@render labelFields('rack','Rack labels','From 90 × 130 mm up, the label also lists what is on the rack. Smaller labels hold the QR code and the rack name side by side, or one above the other on a tall label, with the name as large as it fits.')}
  {@render labelFields('product','Product labels','The QR code, product name, code, metal and stock.')}
 </Tabs.Content>

 <Tabs.Content value="account" class="min-w-0 rounded-lg border p-4 sm:p-5">
  {#if store.user}<h2 class="mb-4 font-semibold">Your account</h2><dl class="facts"><div><dt>Name</dt><dd>{store.user.name}</dd></div><div><dt>Email</dt><dd>{store.user.email}</dd></div><div><dt>Role</dt><dd class="capitalize">{store.user.role}</dd></div><div><dt>Username</dt><dd>{store.user.username||'Not set yet'}</dd></div></dl>
   {#if !store.user.username}<form class="mt-4 grid max-w-sm gap-2" onsubmit={saveUsername}>
    <label class="grid gap-1.5"><span class="label">Username: sign in with it, and other businesses find you by it. It cannot change later, and only one account can hold it.</span><Input bind:value={username} required pattern={patterns.username} minlength={3} maxlength={30} autocapitalize="none" autocomplete="username" placeholder="ramesh.patel" title="3–30 letters, numbers, dots, hyphens or underscores"/></label>
    {#if nameError}<p class="text-destructive" role="alert">{nameError}</p>{/if}
    <Button type="submit" class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" disabled={nameBusy}><Save data-icon="inline-start"/>{nameBusy?'Saving…':'Save username'}</Button>
   </form>{/if}
   <form class="mt-6 grid max-w-sm gap-2 border-t pt-4" onsubmit={changePassword}>
    <h3 class="font-medium">Change password</h3>
    <p class="label">This signs out your other devices, so anyone using your old password is out too; this one stays signed in. If someone else chose your first password, change it now. Once you have a main device (see Devices), change it there.</p>
    <label class="grid gap-1.5"><span class="label">Current password</span><Input bind:value={pass.current} type="password" required maxlength={72} autocomplete="current-password"/></label>
    <label class="grid gap-1.5"><span class="label">New password (8–72 characters)</span><Input bind:value={pass.next} type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
    <label class="grid gap-1.5"><span class="label">New password again</span><Input bind:value={pass.again} type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
    {#if passError}<p class="text-destructive" role="alert">{passError}</p>{/if}
    <Button type="submit" variant="outline" class="justify-self-start max-sm:w-full max-sm:justify-self-stretch" disabled={passBusy}><Save data-icon="inline-start"/>{passBusy?'Saving…':'Change password'}</Button>
   </form>
   <div class="mt-4"><Button variant="outline" onclick={logout}><LogOut data-icon="inline-start"/>Log out</Button></div>
   <section class="border-destructive/40 mt-6 grid max-w-xl gap-2 rounded-lg border p-4">
    <h3 class="text-destructive font-medium">Delete account</h3>
    <p class="label">{store.user.role==='owner'?(store.firms.length>1?`Your account runs ${store.firms.length} companies (${store.firms.map(f=>f.name).join(', ')}): deleting it deletes every one of them with every record, file, backup and team account.`:`Your account is ${store.company.name}: deleting it deletes the business with every record, file, backup and team account.`):'Only your own account is deleted; the business and its data stay.'} It takes your password and a code sent to {store.user.email}. The account is then locked for 15 days and every device is signed out; to keep it, sign in before then and tick Keep my account. After 15 days it is deleted for good.</p>
    {#if store.user.root}<p class="font-medium">This is the root account of AnnexPrime, the only one this server will ever have, so it cannot be deleted.</p>
    {:else if !del.open}<Button type="button" variant="outline" class="text-destructive justify-self-start" onclick={()=>del.open=true}><Trash2 data-icon="inline-start"/>Delete my account…</Button>
    {:else}<form class="grid gap-2" onsubmit={deleteStep}>
     <label class="grid gap-1.5"><span class="label">Step 1: your password</span><Input bind:value={del.password} type="password" required maxlength={72} autocomplete="current-password" disabled={del.sent}/></label>
     {#if del.sent}<label class="grid gap-1.5"><span class="label">Step 2: the 6-digit code emailed to {store.user.email}</span><Input bind:value={del.code} required inputmode="numeric" pattern={"[0-9]{6}"} maxlength={6} autocomplete="one-time-code"/></label>{/if}
     {#if del.error}<p class="text-destructive" role="alert">{del.error}</p>{/if}
     <div class="flex flex-wrap gap-2"><Button type="submit" variant="destructive" disabled={del.busy}>{del.busy?'Please wait…':del.sent?'Delete my account in 15 days':'Email me a code'}</Button><Button type="button" variant="outline" onclick={()=>del={password:'',code:'',sent:false,busy:false,error:'',open:false}}>Cancel</Button></div>
    </form>{/if}
   </section>{/if}
 </Tabs.Content>

 <Tabs.Content value="devices" class="min-w-0 rounded-lg border p-4 sm:p-5"><Devices {store} {logout}/></Tabs.Content>
 </div>
</Tabs.Root>
