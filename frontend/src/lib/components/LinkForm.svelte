<script lang="ts">
 import { untrack } from 'svelte';
 import { Cloud, ImagePlus, KeyRound, Search, Trash2 } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Textarea } from '$lib/components/ui/textarea';
 import Combobox from './Combobox.svelte';
 import SettingToggle from './SettingToggle.svelte';
 import { imageSrc, type Link, type LinkInput } from '$lib/types';
 import { patterns, title } from '$lib/validate';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Makes or edits a customer link, or edits a shopping link made before AnnexOne Cloud. done gets the saved link and, for the one message
 // that can show it, the password typed here. A shop is now a site on AnnexOne Cloud (/cloud), which does its own pages and orders.
 let {store,type,link,done}:{store:WorkspaceStore;type:'shop'|'customer';link?:Link;done:(saved:Link,password:string)=>void}=$props();
 const start=untrack(()=>link);
 const localTime=(iso:string)=>{const d=new Date(iso);return new Date(d.getTime()-d.getTimezoneOffset()*60000).toISOString().slice(0,16)};
 const ends=[['none','No end'],['1','1 day'],['7','7 days'],['30','30 days'],['custom','Choose a date and time']];
 let name=$state(start?.name||'');let ending=$state(start?.expiresAt?'custom':'none');let endsAt=$state(start?.expiresAt?localTime(start.expiresAt):'');
 let bannerImage=$state(start?.bannerImage||'');let bannerTitle=$state(start?.bannerTitle||'');let bannerText=$state(start?.bannerText||'');
 // Search and sharing (a shopping link): its title and picture are the banner's; the description and search words are its own.
 let description=$state(start?.description||'');let keywords=$state((start?.keywords??[]).join(', '));let noIndex=$state(!!start?.noIndex);
 let slug=$state(start?.slug||'');
 let customerId=$state(start?.customerId||'');let login=$state(start?.login||'');let autoLogin='';let password=$state('');let reveal=$state(false);
 let busy=$state(false);let uploading=$state(false);let error=$state('');
 let customers=$derived(store.records.filter(r=>r.kind==='customers').map(c=>({value:c.id,label:c.name,hint:c.phones[0]||c.code,text:[c.name,c.businessName,c.code,...c.phones].join(' ')})));
 // A first user ID that is easy to read out: the customer's phone number, or else their code. It follows a change of customer
 // until someone types their own, so picking the wrong customer first cannot leave another person's number as the ID.
 function pickCustomer(id:string){const c=store.records.find(r=>r.id===id);if(!c||(login&&login!==autoLogin))return;login=autoLogin=(c.phones[0]?.replace(/\D/g,'').slice(-10)||c.code).toLowerCase()}
 // No look-alike letters, since it is often read out over the phone.
 function makePassword(){const letters='abcdefghjkmnpqrstuvwxyzABCDEFGHJKMNPQRSTUVWXYZ23456789';password=Array.from(crypto.getRandomValues(new Uint32Array(10)),n=>letters[n%letters.length]).join('');reveal=true}
 const expiresAt=()=>ending==='none'?undefined:ending==='custom'?(endsAt?new Date(endsAt).toISOString():undefined):new Date(Date.now()+Number(ending)*86400000).toISOString();
 async function addBanner(e:Event){const input=e.currentTarget as HTMLInputElement;const file=input.files?.[0];if(!file)return;uploading=true;error='';try{bannerImage=await store.addImage(file,'banners')}catch(err){error=(err as Error).message}finally{uploading=false;input.value=''}}
 async function save(e:SubmitEvent){e.preventDefault();error='';
  if(ending==='custom'&&!endsAt){error='Choose the date and time the link ends.';return}
  if(type==='customer'&&!customerId){error='Choose the customer.';return}
  const shop=type==='shop';
  const input:LinkInput={type,name,expiresAt:expiresAt(),bannerImage,bannerTitle,bannerText:shop?'':bannerText,description:shop?description.trim():'',keywords:shop?keywords.split(',').map(k=>k.trim()).filter(Boolean):[],noIndex:shop&&noIndex,slug:shop?slug.trim():'',customerId,login,password};
  busy=true;try{const reply=start?await store.updateLink(start.id,input):await store.createLink(input);done(reply.data,password)}catch(err){error=(err as Error).message}finally{busy=false}}
</script>

<form class="grid gap-4" onsubmit={save}>
 <label class="field"><span class="label">Link name, for your team</span><Input bind:value={name} required minlength={2} maxlength={100} oninput={title} placeholder={type==='shop'?'Diwali Collection':'Ramesh Patel Account'}/></label>

 {#if type==='customer'}
  <div class="grid gap-3 rounded-md border p-3">
   <div class="field"><span class="label">Customer</span><Combobox options={customers} bind:value={customerId} label="Customer" placeholder="Search customers…" onchange={pickCustomer}/></div>
   <div class="grid-form">
    <label class="field"><span class="label">User ID</span><Input bind:value={login} required pattern={patterns.username} minlength={3} maxlength={30} autocapitalize="none" autocomplete="off" title="3–30 letters, numbers, dots, hyphens or underscores"/></label>
    <div class="field"><span class="label">{start?'New password (blank keeps the old one)':'Password'}</span><div class="flex gap-2"><Input bind:value={password} type={reveal?'text':'password'} required={!start} minlength={8} maxlength={72} autocomplete="new-password"/><Button type="button" variant="outline" onclick={makePassword}><KeyRound data-icon="inline-start"/>Make one</Button></div></div>
   </div>
   <p class="label">The customer signs in with these to see their invoices, payments, orders and balance. The password is stored scrambled and cannot be shown again. Changing it signs them out.</p>
  </div>
 {:else}
  <div class="flex items-start gap-3 rounded-md border bg-muted/40 p-3"><Cloud class="mt-0.5 size-4 shrink-0"/><p class="label text-[13px]">This shopping link was made before AnnexOne Cloud. Its orders stay here. Your shop's website now lives on <a href="/cloud" class="font-medium text-foreground underline underline-offset-2">AnnexOne Cloud</a>, with your public products from AnnexOne.</p></div>
 {/if}

 <div class="grid-form">
  <label class="field"><span class="label">Link stays open for</span><NativeSelect class="w-full" bind:value={ending}>{#each ends as [value,label] (value)}<option {value}>{label}</option>{/each}</NativeSelect></label>
  {#if ending==='custom'}<label class="field"><span class="label">Ends on</span><Input bind:value={endsAt} type="datetime-local" required/></label>{/if}
 </div>

 {#if type==='shop'}<div class="grid gap-3 rounded-md border p-3">
  <div class="grid gap-0.5"><span class="flex items-center gap-2 font-medium"><Search class="size-4"/>Search and sharing</span><span class="label">What Google and shared links (WhatsApp, Facebook) show of this shop. Products get their own pages in search from their names, photos and descriptions.</span></div>
  <label class="field"><span class="label">Title (blank: the link name with your business name)</span><Input bind:value={bannerTitle} maxlength={120} placeholder={`${name||'Diwali Collection'} | ${store.company.name}`}/></label>
  <label class="field"><span class="label">Description ({description.length}/300; about 160 show in search)</span><Textarea bind:value={description} rows={3} maxlength={300} placeholder="Hallmarked gold and silver jewellery from Surat. See every design with its weight and order online."/></label>
  <label class="field"><span class="label">Search words, separated by commas (up to 15)</span><Input bind:value={keywords} maxlength={700} placeholder="gold jewellery, silver anklets, surat"/></label>
  {@render picture('Picture for shared links (1200 × 630 looks best)')}
  {#if !noIndex}<div class="grid gap-0.5 rounded-md bg-muted/50 p-3" aria-label="Search preview"><span class="truncate text-xs text-muted-foreground">{slug||'Your shop\'s address'}</span><span class="truncate text-base text-blue-800">{bannerTitle.trim()||`${name||'Your shop'} | ${store.company.name}`}</span><span class="line-clamp-2 text-xs text-muted-foreground">{description.trim()||'Add a description: search shows one made from your business name and city until then.'}</span></div>{/if}
  <SettingToggle bind:checked={noIndex} hint="The shop still opens for anyone with its address.">Keep this shop out of search engines</SettingToggle>
 </div>{/if}

 {#snippet picture(label:string)}
  {#if bannerImage}<div class="relative"><img src={imageSrc(bannerImage)} alt="Banner" class="max-h-40 w-full rounded-md object-cover"/><Button type="button" variant="outline" size="icon" class="absolute top-2 right-2 bg-white" aria-label="Remove banner image" onclick={()=>bannerImage=''}><Trash2/></Button></div>
  {:else}<label class="flex cursor-pointer items-center justify-center gap-2 rounded-md border border-dashed py-5 text-muted-foreground hover:bg-muted"><ImagePlus class="size-4"/>{uploading?'Uploading…':label}<input type="file" accept="image/*" class="sr-only" disabled={uploading} onchange={addBanner}/></label>{/if}
 {/snippet}

 {#if type==='customer'}<div class="grid gap-3 rounded-md border p-3">
  <span class="label">Banner on top of the link (optional)</span>
  {@render picture('Add a banner image')}
  <label class="field"><span class="label">Banner title</span><Input bind:value={bannerTitle} maxlength={120} placeholder="Your account"/></label>
  <label class="field"><span class="label">Banner text</span><Textarea bind:value={bannerText} rows={2} maxlength={300}/></label>
 </div>{/if}
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
 <Button type="submit" disabled={busy||uploading}>{busy?'Saving…':start?'Save link':'Create link'}</Button>
</form>
