<script lang="ts">
 import { untrack } from 'svelte';
 import { ImagePlus, KeyRound, Trash2 } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import Combobox from './Combobox.svelte';
 import { groupPath, imageSrc, linkFields, linkKind, retailFields, type Link, type LinkInput, type LinkKind, type LinkPay, type Metal } from '$lib/types';
 import { lower, patterns, title } from '$lib/validate';
 import { domain } from '$lib/site';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Makes or edits a shopping link or a customer link. done gets the saved link and, for the one message that can show it, the password typed here.
 // A shopping link is retail (a price a piece, paid online through AnnexOne or later; no weight, touch or wastage) or wholesale (weight,
 // touch, variants and quantity prices; the business confirms the price). Either is laid out by category, with comments under products.
 let {store,type,link,done}:{store:WorkspaceStore;type:'shop'|'customer';link?:Link;done:(saved:Link,password:string)=>void}=$props();
 const start=untrack(()=>link);
 const localTime=(iso:string)=>{const d=new Date(iso);return new Date(d.getTime()-d.getTimezoneOffset()*60000).toISOString().slice(0,16)};
 const ends=[['none','No end'],['1','1 day'],['7','7 days'],['30','30 days'],['custom','Choose a date and time']];
 let name=$state(start?.name||'');let ending=$state(start?.expiresAt?'custom':'none');let endsAt=$state(start?.expiresAt?localTime(start.expiresAt):'');
 let bannerImage=$state(start?.bannerImage||'');let bannerTitle=$state(start?.bannerTitle||'');let bannerText=$state(start?.bannerText||'');
 let about=$state(start?.about||'');let showAddress=$state(!!start?.showAddress);let slug=$state(start?.slug||'');
 let metal=$state<Metal>((start?.metal as Metal)||untrack(()=>store.metal));
 let reach=$state(start?.productIds?.length?'picked':start?.categories?.length?'category':start?.group?'group':'all');let cats=$state<string[]>(start?.categories??[]);let group=$state(start?.group||'');let picked=$state<string[]>(start?.productIds??[]);let find=$state('');
 let kind=$state<LinkKind>(start?linkKind(start):'wholesale');let pay=$state<LinkPay>(start?.pay||'both');let comments=$state(!start?.noComments);
 let show=$state<string[]>((start?.show??['photos','group','purity','available','touches']).filter(f=>f!=='category'));
 let fields=$derived(kind==='retail'?linkFields.filter(([k])=>retailFields.includes(k)):linkFields);
 let customerId=$state(start?.customerId||'');let login=$state(start?.login||'');let autoLogin='';let password=$state('');let reveal=$state(false);
 let busy=$state(false);let uploading=$state(false);let error=$state('');
 let products=$derived(store.records.filter(r=>r.kind==='products'&&r.metal===metal));
 // The metal's range groups by place (Chain, Chain / Rope 50–60): a link to one shows its products and those of the groups inside it.
 let groups=$derived.by(()=>{const all=(store.company.rangeGroups??[]);return [...new Set(all.filter(g=>g.metal===metal).map(g=>groupPath(all,g)))].sort()});
 let listed=$derived.by(()=>{const q=find.trim().toLowerCase();return products.filter(p=>!q||`${p.name} ${p.code} ${p.category}`.toLowerCase().includes(q)).slice(0,200)});
 let customers=$derived(store.records.filter(r=>r.kind==='customers').map(c=>({value:c.id,label:c.name,hint:c.phones[0]||c.code,text:[c.name,c.businessName,c.code,...c.phones].join(' ')})));
 // A first user ID that is easy to read out: the customer's phone number, or else their code. It follows a change of customer
 // until someone types their own, so picking the wrong customer first cannot leave another person's number as the ID.
 function pickCustomer(id:string){const c=store.records.find(r=>r.id===id);if(!c||(login&&login!==autoLogin))return;login=autoLogin=(c.phones[0]?.replace(/\D/g,'').slice(-10)||c.code).toLowerCase()}
 // No look-alike letters, since it is often read out over the phone.
 function makePassword(){const letters='abcdefghjkmnpqrstuvwxyzABCDEFGHJKMNPQRSTUVWXYZ23456789';password=Array.from(crypto.getRandomValues(new Uint32Array(10)),n=>letters[n%letters.length]).join('');reveal=true}
 const expiresAt=()=>ending==='none'?undefined:ending==='custom'?(endsAt?new Date(endsAt).toISOString():undefined):new Date(Date.now()+Number(ending)*86400000).toISOString();
 const togglePicked=(id:string,on:boolean)=>{picked=on?[...picked,id]:picked.filter(x=>x!==id)};
 const toggleShow=(key:string,on:boolean)=>{show=on?[...show,key]:show.filter(x=>x!==key)};
 async function addBanner(e:Event){const input=e.currentTarget as HTMLInputElement;const file=input.files?.[0];if(!file)return;uploading=true;error='';try{bannerImage=await store.addImage(file,'banners')}catch(err){error=(err as Error).message}finally{uploading=false;input.value=''}}
 async function save(e:SubmitEvent){e.preventDefault();error='';
  if(ending==='custom'&&!endsAt){error='Choose the date and time the link ends.';return}
  if(type==='shop'&&reach==='group'&&!group){error='Choose a range group.';return}
  if(type==='shop'&&reach==='picked'&&!picked.length){error='Tick at least one product.';return}
  if(type==='shop'&&reach==='category'&&!cats.length){error='Tick at least one category.';return}
  if(type==='customer'&&!customerId){error='Choose the customer.';return}
  const input:LinkInput={type,name,expiresAt:expiresAt(),bannerImage,bannerTitle,bannerText,about,showAddress,slug:type==='shop'?slug.trim():'',metal:type==='shop'?metal:'',group:reach==='group'?group:'',productIds:reach==='picked'?picked:[],categories:reach==='category'?cats:[],show:kind==='retail'?show.filter(f=>retailFields.includes(f)):show,kind,pay:kind==='retail'?pay:'',noComments:!comments,customerId,login,password};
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
  <div class="grid gap-3 rounded-md border p-3">
   <div class="grid gap-2 sm:grid-cols-2" role="radiogroup" aria-label="What this link sells">
    {#each [['retail','Retail','A price a piece. Buyers pick the pieces and pay online or later. No weight, touch or wastage shows.'],['wholesale','Wholesale (B2B)','By weight and touch, with variants, weights and quantity prices. You confirm the price after the order.']] as [value,label,hint] (value)}
     <label class={['flex cursor-pointer items-start gap-2.5 rounded-lg border p-3',kind===value&&'border-black ring-1 ring-black']}><input type="radio" class="mt-1" name="kind" {value} bind:group={kind}/><span><span class="font-medium">{label}</span><span class="label block">{hint}</span></span></label>
    {/each}
   </div>
   {#if kind==='retail'}<div class="field"><span class="label">How buyers pay. Online payments go through AnnexOne's PhonePe, which pays your share to the bank account in Settings → Business.</span>
    <div class="flex flex-wrap gap-1.5" role="radiogroup" aria-label="How buyers pay">{#each [['both','Online or later'],['online','Online only'],['later','Later (you collect)']] as [value,label] (value)}<label class="choice"><input type="radio" class="sr-only" name="pay" {value} bind:group={pay}/>{label}</label>{/each}</div>
    <span class="label text-xs">Each product sells at its own RS price a piece (on the product, under Retail price), or at its variants' prices.</span>
   </div>{/if}
   {#if !store.settings.oneMetal&&!start}<div class="flex flex-wrap gap-1.5" role="radiogroup" aria-label="Metal">{#each store.settings.metals.map(x=>x.name) as m (m)}<label class="choice"><input type="radio" class="sr-only" name="metal" value={m} bind:group={metal}/>{m}</label>{/each}</div>{/if}
   <div class="flex flex-wrap gap-1.5" role="radiogroup" aria-label="Products on this link">{#each [['all',`All ${metal.toLowerCase()} products`],['picked','Products I choose'],['category','Products of categories'],['group','Products of a range group']] as [value,label] (value)}<label class="choice"><input type="radio" class="sr-only" name="reach" {value} bind:group={reach}/>{label}</label>{/each}</div>
   {#if reach==='category'}<div class="field"><span class="label">Categories: the link shows every {metal.toLowerCase()} product in them, and new ones as you add them</span>
    <div class="grid max-h-56 grid-cols-2 gap-1 overflow-y-auto rounded-md border p-1 sm:grid-cols-3">{#each store.categories as c (c)}<label class="flex cursor-pointer items-center gap-2 rounded px-2 py-1 hover:bg-muted"><input type="checkbox" checked={cats.includes(c)} onchange={e=>cats=e.currentTarget.checked?[...cats,c]:cats.filter(x=>x!==c)}/><span class="min-w-0 truncate">{c}</span><span class="label ml-auto shrink-0 text-xs">{products.filter(p=>p.category===c).length}</span></label>{:else}<p class="label px-2 py-2">No categories yet: type one on a product, or add them under Settings → Metal and weights.</p>{/each}</div></div>
   {:else if reach==='group'}<label class="field"><span class="label">Range group (and the groups inside it)</span><select class="select" bind:value={group}><option value="">Choose…</option>{#if group&&!groups.includes(group)}<option value={group}>{group} (no such group now)</option>{/if}{#each groups as g (g)}<option>{g}</option>{/each}</select></label>
   {:else if reach==='picked'}<div class="grid gap-2"><Input aria-label="Search products" placeholder="Search products…" bind:value={find}/><ul class="grid max-h-56 gap-0.5 overflow-y-auto rounded-md border p-1">{#each listed as p (p.id)}<li><label class="flex cursor-pointer items-center gap-2 rounded px-2 py-1.5 hover:bg-muted"><input type="checkbox" checked={picked.includes(p.id)} onchange={e=>togglePicked(p.id,e.currentTarget.checked)}/><span class="min-w-0 truncate">{p.name}</span><span class="label ml-auto shrink-0">{p.code}</span></label></li>{:else}<li class="label px-2 py-2">No products match.</li>{/each}</ul><span class="label">{picked.length} chosen</span></div>{/if}
   <div class="field"><span class="label">What customers can see of each product. The name, category{kind==='retail'?' and price':''} always show; purchase rates and racks never do.</span>
    <div class="grid grid-cols-2 gap-1 sm:grid-cols-3">{#each fields as [key,label] (key)}<label class="flex cursor-pointer items-center gap-2 rounded px-1 py-1 hover:bg-muted"><input type="checkbox" checked={show.includes(key)} onchange={e=>toggleShow(key,e.currentTarget.checked)}/>{label}</label>{/each}</div>
   </div>
  </div>
 {/if}

 <div class="grid-form">
  <label class="field"><span class="label">Link stays open for</span><select class="select" bind:value={ending}>{#each ends as [value,label] (value)}<option {value}>{label}</option>{/each}</select></label>
  {#if ending==='custom'}<label class="field"><span class="label">Ends on</span><Input bind:value={endsAt} type="datetime-local" required/></label>{/if}
 </div>

 <div class="grid gap-3 rounded-md border p-3">
  <span class="label">Banner on top of the link (optional)</span>
  {#if bannerImage}<div class="relative"><img src={imageSrc(bannerImage)} alt="Banner" class="max-h-40 w-full rounded-md object-cover"/><Button type="button" variant="outline" size="icon" class="absolute top-2 right-2 bg-white" aria-label="Remove banner image" onclick={()=>bannerImage=''}><Trash2/></Button></div>
  {:else}<label class="flex cursor-pointer items-center justify-center gap-2 rounded-md border border-dashed py-5 text-muted-foreground hover:bg-muted"><ImagePlus class="size-4"/>{uploading?'Uploading…':'Add a banner image'}<input type="file" accept="image/*" class="sr-only" disabled={uploading} onchange={addBanner}/></label>{/if}
  <label class="field"><span class="label">Banner title</span><Input bind:value={bannerTitle} maxlength={120} placeholder="New arrivals for Diwali"/></label>
  <label class="field"><span class="label">Banner text</span><Textarea bind:value={bannerText} rows={2} maxlength={300}/></label>
 </div>
 {#if type==='shop'}<div class="grid gap-3 rounded-md border p-3">
  <span class="label">The shop's own pages: About us, and Contact us with your phone, email and a message form</span>
  <label class="field"><span class="label">About us (optional; blank shows the banner text)</span><Textarea bind:value={about} rows={4} maxlength={3000} placeholder="Since 1998 we make hallmarked gold jewellery in Rajkot…"/></label>
  <label class="flex items-center gap-2"><input type="checkbox" bind:checked={showAddress}/>Show the business address on Contact us</label>
  <label class="flex items-center gap-2"><input type="checkbox" bind:checked={comments}/>Buyers can comment on products and give stars (you reply or hide them in Links → Comments)</label>
  {#if domain}<label class="field"><span class="label">Own web address (optional; the usual link keeps working)</span>
   <span class="flex items-center gap-2"><span class="label shrink-0">https://</span><Input bind:value={slug} minlength={3} maxlength={40} pattern={patterns.slug} oninput={lower} autocapitalize="none" autocomplete="off" spellcheck="false" placeholder="shreeram" title="3–40 lowercase letters, numbers or single hyphens"/><span class="label shrink-0">.{domain}</span></span>
  </label>{/if}
 </div>{/if}
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
 <Button type="submit" disabled={busy||uploading}>{busy?'Saving…':start?'Save link':'Create link'}</Button>
</form>
