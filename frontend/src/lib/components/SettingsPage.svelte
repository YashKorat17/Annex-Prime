<script lang="ts">
 import { LogOut, Printer, Save } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { businessTypes, grams, imageSrc, printOf, pageSizes, copyNames, printParts } from '$lib/types';
 import { patterns, upper, validPhone, validGSTIN, title } from '$lib/validate';
 import { labelPresets, getLabelSize, setLabelSize, printLabels } from '$lib/labels';
 let {store, canEdit, logout}:{store:WorkspaceStore;canEdit:boolean;logout:()=>void}=$props();
 let labelSize=$state(getLabelSize());let busy=$state(false);let error=$state('');
 let c=$derived(store.company);
 // Print settings belong to the company: everyone's printouts and PDFs follow them.
 let ps=$state((()=>printOf(store.company))());let printBusy=$state(false);let printError=$state('');
 const toggle=(list:string[],key:string,on:boolean)=>on?[...list,key]:list.filter(x=>x!==key);
 async function uploadSign(e:Event){const input=e.currentTarget as HTMLInputElement;const file=input.files?.[0];if(!file)return;printBusy=true;printError='';try{ps.signImage=await store.addImage(file,'signatures')}catch(err){printError=(err as Error).message}finally{printBusy=false;input.value=''}}
 async function savePrint(){if(!ps.copies.length){printError='Choose at least one copy to print.';return}printBusy=true;printError='';try{toast.success((await store.updatePrint({...ps,copies:copyNames.filter(x=>ps.copies.includes(x))})).message)}catch(err){printError=(err as Error).message}finally{printBusy=false}}
 async function save(e:SubmitEvent){e.preventDefault();error='';const f=Object.fromEntries(new FormData(e.currentTarget as HTMLFormElement)) as Record<string,string>;
  if(!validPhone(f.phone)){error='Enter a valid business phone number: 7–15 digits.';return}
  if(!validGSTIN(f.gstin)){error='GSTIN must be 15 characters, like 24ABCDE1234F1Z5.';return}
  busy=true;try{toast.success((await store.updateCompany({...c,...f})).message)}catch(err){error=(err as Error).message}finally{busy=false}}
</script>
<div class="grid max-w-3xl gap-6">
 <section class="rounded-lg border p-5">
  <h2 class="font-semibold">Business details</h2><p class="label mb-4">Printed on statements and record printouts. Company ID: <strong>{c.slug}</strong> · Fine in metal stock: Gold {grams(c.goldMg||0)} · Silver {grams(c.silverMg||0)}</p>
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
   {#if canEdit}<Button type="submit" class="justify-self-start" disabled={busy}><Save data-icon="inline-start"/>{busy?'Saving…':'Save business details'}</Button>{:else}<p class="label">Only the owner and administrators can change business details.</p>{/if}
  </form>
 </section>
 <section class="rounded-lg border p-5"><h2 class="font-semibold">Printing</h2><p class="label mb-4">Invoices, estimates, orders, payments, statements and their PDFs follow these settings, for everyone in the business.</p>
  <fieldset class="grid gap-5" disabled={!canEdit||printBusy}>
   <div class="grid gap-4 sm:grid-cols-2">
    <label class="grid gap-1.5"><span class="label">Page size</span><select class="select" bind:value={ps.pageSize}>{#each pageSizes as s}<option value={s}>{s}{s==='A4'?' (210 × 297 mm)':s==='A5'?' (148 × 210 mm)':s==='Letter'?' (8.5 × 11 in)':' (8.5 × 14 in)'}</option>{/each}</select></label>
    <div class="grid gap-1.5"><span class="label">Copies on one page</span><div class="flex flex-wrap gap-2" role="radiogroup" aria-label="Copies on one page">{#each [[1,'One copy a page'],[2,'Two copies a page, side by side (landscape)']] as [n,label]}<label class="choice"><input type="radio" class="sr-only" value={n} bind:group={ps.perPage}/>{label}</label>{/each}</div></div>
   </div>
   <div class="grid gap-1.5"><span class="label">Copies to print, each marked at the top</span><div class="flex flex-wrap gap-4">{#each copyNames as name}<label class="flex items-center gap-2"><input type="checkbox" checked={ps.copies.includes(name)} onchange={e=>ps.copies=toggle(ps.copies,name,e.currentTarget.checked)}/>{name}</label>{/each}</div></div>
   {#each printParts as [group,parts]}<div class="grid gap-1.5"><span class="label">{group} details to show</span><div class="grid gap-2 sm:grid-cols-3">{#each parts as [key,label]}<label class="flex items-center gap-2"><input type="checkbox" checked={ps.show.includes(key)} onchange={e=>ps.show=toggle(ps.show,key,e.currentTarget.checked)}/>{label}</label>{/each}</div></div>{/each}
   <div class="grid gap-3 sm:grid-cols-[auto_1fr] sm:items-end">
    <div class="grid h-24 w-48 place-items-center rounded-md border bg-white">{#if ps.signImage}<img src={imageSrc(ps.signImage)} alt="Authorised signature" class="max-h-20 max-w-44 object-contain"/>{:else}<span class="label">No signature image</span>{/if}</div>
    <div class="grid gap-2">
     <label class="grid gap-1.5"><span class="label">Signature label</span><Input bind:value={ps.signLabel} maxlength={60} placeholder="Authorised Signatory"/></label>
     <div class="flex flex-wrap gap-2"><label class="inline-flex cursor-pointer items-center gap-2 rounded-md border px-3 py-1.5 text-sm hover:bg-muted"><input type="file" accept="image/*" class="sr-only" onchange={uploadSign}/>{ps.signImage?'Change signature':'Upload signature'}</label>{#if ps.signImage}<Button variant="ghost" onclick={()=>ps.signImage=''}>Remove</Button>{/if}</div>
     <span class="label">A photo or scan of the signature (or stamp) on white. Without one, printouts leave a line to sign on.</span>
    </div>
   </div>
  </fieldset>
  {#if printError}<p class="mt-3 text-destructive" role="alert">{printError}</p>{/if}
  <div class="mt-4">{#if canEdit}<Button onclick={savePrint} disabled={printBusy}><Save data-icon="inline-start"/>{printBusy?'Saving…':'Save print settings'}</Button>{:else}<p class="label">Only the owner and administrators can change print settings.</p>{/if}</div>
 </section>
 {#if store.user}<section class="rounded-lg border p-5"><h2 class="mb-4 font-semibold">Your account</h2><dl class="facts"><div><dt>Name</dt><dd>{store.user.name}</dd></div><div><dt>Email</dt><dd>{store.user.email}</dd></div><div><dt>Role</dt><dd class="capitalize">{store.user.role}</dd></div><div><dt>Password</dt><dd>Change it with “Forgot password” on the sign-in page.</dd></div></dl>
  <div class="mt-4"><Button variant="outline" onclick={logout}><LogOut data-icon="inline-start"/>Sign out</Button></div></section>{/if}
 <section class="rounded-lg border p-5"><h2 class="mb-1 font-semibold">Label printing</h2><p class="label mb-4">Rack and product QR labels print one per page at this size, saved for this computer and its label printer. Rack 4 × 6 sheets always print at 4 × 6 inches.</p>
  <div class="grid gap-4 sm:grid-cols-3">
   <label class="grid gap-1.5 sm:col-span-3"><span class="label">Label size</span><select class="select" value={labelPresets.find(p=>p.w===labelSize.w&&p.h===labelSize.h)?.name??'custom'} onchange={e=>{const p=labelPresets.find(x=>x.name===e.currentTarget.value);if(p){labelSize={w:p.w,h:p.h};setLabelSize(labelSize)}}}>{#each labelPresets as p}<option value={p.name}>{p.name}</option>{/each}<option value="custom">Custom size</option></select></label>
   <label class="grid gap-1.5"><span class="label">Width (mm)</span><Input type="number" min="10" max="300" step="1" value={labelSize.w} onchange={e=>{const w=Number(e.currentTarget.value);if(w>=10&&w<=300){labelSize={...labelSize,w};setLabelSize(labelSize)}}}/></label>
   <label class="grid gap-1.5"><span class="label">Height (mm)</span><Input type="number" min="10" max="300" step="1" value={labelSize.h} onchange={e=>{const h=Number(e.currentTarget.value);if(h>=10&&h<=300){labelSize={...labelSize,h};setLabelSize(labelSize)}}}/></label>
   <div class="grid content-end"><Button variant="outline" onclick={()=>printLabels([{qr:'TEST-LABEL',title:'Test label',lines:[`${labelSize.w} × ${labelSize.h} mm`,'AnnexPrime']}],labelSize)}><Printer data-icon="inline-start"/>Print test label</Button></div>
  </div></section>
</div>
