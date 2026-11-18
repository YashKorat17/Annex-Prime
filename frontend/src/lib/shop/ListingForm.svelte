<script lang="ts">
 import { ArrowLeft, ArrowLeftRight, Gem, ImagePlus, LoaderCircle, PackageSearch, Plus, Save, Trash2, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import { imageUrl, openListing, saveListing, uploadPhoto } from './api';
 import { money, percent } from './format';
 import { shrink } from './host';
 import { blankVariant, unitPaise, type Listing, type ShopHost, type ShopProductSeed } from './types';
 // A listing, new or the seller's own: start from one of the business's products (its name, category, metal, notes, photos and the touches it
 // holds come in) or write one from nothing. Variants are what a buyer picks; each has a touch, wastage, rate, weight and price, any of them
 // left blank. Inputs show percent, rupees and grams; the listing keeps hundredths of a percent, paise and milligrams.
 let {host,id}:{host:ShopHost;id?:string}=$props();
 type Row={id:string;name:string;touch?:number;wastage?:number;rate?:number;weight?:number;price?:number;minQty?:number;inStock:boolean};
 const toRow=(v:Listing['variants'][number]):Row=>({id:v.id,name:v.name,touch:v.touchBps?v.touchBps/100:undefined,wastage:v.wastageBps?v.wastageBps/100:undefined,rate:v.ratePaise?v.ratePaise/100:undefined,weight:v.weightMg?v.weightMg/1000:undefined,price:v.pricePaise?v.pricePaise/100:undefined,minQty:v.minQty||undefined,inStock:v.inStock});
 const toVariant=(r:Row)=>({...blankVariant(),id:r.id,name:r.name.trim(),touchBps:Math.round((r.touch||0)*100),wastageBps:Math.round((r.wastage||0)*100),ratePaise:Math.round((r.rate||0)*100),weightMg:Math.round((r.weight||0)*1000),pricePaise:Math.round((r.price||0)*100),minQty:Math.round(r.minQty||0),inStock:r.inStock});
 let title=$state('');let description=$state('');let category=$state('');let metal=$state(host.metal);let images=$state<string[]>([]);let active=$state(true);let productId=$state('');
 let rows=$state<Row[]>([{...toRow(blankVariant()),inStock:true}]);
 let loading=$state(!!id);let busy=$state(false);let uploading=$state(0);let error=$state('');let find=$state('');
 $effect(()=>{if(!id)return;loading=true;openListing(id).then(p=>{const l=p.listing;if(!p.mine){error='Only its seller changes a listing.';return}
  title=l.title;description=l.description;category=l.category;metal=l.metal||host.metal;images=[...l.images];active=l.active;productId=l.productId??'';rows=l.variants.map(toRow)}).catch(e=>error=(e as Error).message).finally(()=>loading=false)});
 let products=$derived.by(()=>{const q=find.trim().toLowerCase();return q?host.products.filter(p=>`${p.name} ${p.category}`.toLowerCase().includes(q)).slice(0,8):[]});
 // A product's photos are the business's own, so they are copied onto the shop, where every business can see them.
 async function fromProduct(p:ShopProductSeed){find='';productId=p.id;title=p.name;metal=p.metal||metal;description||=p.notes;
  category=host.categories.find(c=>c.toLowerCase()===p.category.toLowerCase())??category;
  rows=p.imitation||!p.touches.length?[{...toRow(blankVariant()),name:p.imitation?'Standard':''}]:p.touches.map(t=>({...toRow(blankVariant()),name:`${percent(t)} touch`,touch:t/100,wastage:p.wastageBps?p.wastageBps/100:undefined}));
  for(const img of p.images.slice(0,8-images.length)){uploading++;try{images.push(await uploadPhoto(await host.productImage(img)))}catch(e){toast.error((e as Error).message)}finally{uploading--}}
  toast.success(`${p.name} filled in: add the rates, weights or prices, then save`)}
 async function addPhotos(e:Event){const input=e.currentTarget as HTMLInputElement;for(const file of [...input.files??[]].slice(0,8-images.length)){uploading++;try{images.push(await uploadPhoto(await shrink(file),file.name))}catch(err){toast.error((err as Error).message)}finally{uploading--}}input.value=''}
 function first(i:number){const [img]=images.splice(i,1);images.unshift(img)}
 async function save(e:SubmitEvent){e.preventDefault();error='';const variants=rows.filter(r=>r.name.trim()||r.rate||r.price||r.weight||r.touch).map(toVariant);
  if(!variants.length){error='Add at least one variant: what a buyer picks, such as 92.5 touch · 10 g.';return}
  if(variants.some(v=>!v.name)){error='Name every variant.';return}
  busy=true;try{const r=await saveListing(id??'',{title:title.trim(),description:description.trim(),category,metal,images,variants,active,productId});toast.success(r.message);host.navigate(`/shop/${r.data.id}`)}catch(err){error=(err as Error).message}finally{busy=false}}
</script>

<form class="mx-auto grid w-full max-w-4xl gap-4" onsubmit={save}>
 <div class="flex flex-wrap items-center gap-2"><Button variant="ghost" size="sm" href={id?`/shop/${id}`:'/shop?tab=selling'}><ArrowLeft data-icon="inline-start"/>Back</Button><h2 class="mr-auto text-xl font-semibold">{id?'Edit listing':'List a product on the AnnexOne Shop'}</h2>
  <Button type="submit" disabled={busy||loading||uploading>0}><Save data-icon="inline-start"/>{busy?'Saving…':id?'Save changes':'Put it on the shop'}</Button></div>
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
 {#if loading}<p class="label py-10 text-center">Loading…</p>{:else}
 {#if !id}<section class="form-card">
  <h3 class="flex items-center gap-2 font-semibold"><PackageSearch class="size-4"/>Start from one of your products <span class="label font-normal">(optional)</span></h3>
  <div class="relative"><Input aria-label="Find one of your products" placeholder="Type a product's name…" bind:value={find}/>
   {#if products.length}<ul class="absolute inset-x-0 top-full z-10 mt-1 grid max-h-72 overflow-y-auto rounded-md border bg-white p-1 shadow-lg dark:bg-card">{#each products as p (p.id)}<li><button type="button" class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm hover:bg-muted" onclick={()=>fromProduct(p)}><Gem class="size-4 text-muted-foreground"/><span class="min-w-0 flex-1 truncate">{p.name}</span><span class="label text-xs">{[p.category,p.metal].filter(Boolean).join(' · ')}</span></button></li>{/each}</ul>{/if}
  </div>
  <p class="label text-xs">Or write the listing below from nothing: a description and photos are enough.</p>
 </section>{/if}

 <section class="form-card grid gap-4">
  <h3 class="font-semibold">What it is</h3>
  <div class="grid gap-4 sm:grid-cols-2">
   <label class="field sm:col-span-2"><span class="label">Title</span><Input required minlength={2} maxlength={160} placeholder="Handmade 92.5 Silver Kada" bind:value={title}/></label>
   <label class="field"><span class="label">Category</span><select class="select" bind:value={category}><option value="">No category</option>{#each host.categories as c (c)}<option value={c}>{c}</option>{/each}</select></label>
   <label class="field"><span class="label">Metal</span><select class="select" bind:value={metal}>{#each host.metals as m (m)}<option value={m}>{m}</option>{/each}</select></label>
   <label class="field sm:col-span-2"><span class="label">Description</span><Textarea maxlength={4000} rows={5} placeholder="Design, finish, sizes, making time, packing…" bind:value={description}/></label>
  </div>
 </section>

 <section class="form-card grid gap-3">
  <div class="flex flex-wrap items-center justify-between gap-2"><h3 class="font-semibold">Photos <span class="label font-normal">{images.length} of 8 · the first is the cover</span></h3>
   {#if images.length<8}<label class="inline-flex cursor-pointer items-center gap-1.5 rounded-md border px-3 py-1.5 text-sm font-medium hover:bg-muted">{#if uploading}<LoaderCircle class="size-4 animate-spin"/>Uploading…{:else}<ImagePlus class="size-4"/>Add photos{/if}<input class="sr-only" type="file" accept="image/jpeg,image/png,image/webp" multiple onchange={addPhotos} disabled={uploading>0}/></label>{/if}</div>
  {#if images.length}<ul class="grid grid-cols-3 gap-2 sm:grid-cols-4 md:grid-cols-6">{#each images as img,i (img)}<li class="group relative aspect-square overflow-hidden rounded-lg border">
   <img src={imageUrl(img)} alt={`Photo ${i+1}`} class="size-full object-cover"/>{#if i===0}<span class="absolute bottom-1 left-1 rounded bg-black/80 px-1.5 text-[10px] font-semibold text-white">Cover</span>{/if}
   <div class="absolute top-1 right-1 flex gap-1">{#if i>0}<button type="button" class="grid size-6 place-items-center rounded bg-white/90 shadow" aria-label="Make it the cover" onclick={()=>first(i)}><ArrowLeftRight class="size-3.5"/></button>{/if}<button type="button" class="grid size-6 place-items-center rounded bg-white/90 text-destructive shadow" aria-label="Remove photo" onclick={()=>images.splice(i,1)}><X class="size-3.5"/></button></div>
  </li>{/each}</ul>{:else}<p class="label">No photos yet. Listings with photos are opened far more often.</p>{/if}
 </section>

 <section class="form-card grid gap-3">
  <div><h3 class="font-semibold">Variants and prices</h3><p class="label text-xs">One row for each touch, weight or design a buyer can pick. A price a piece wins; without one, the price is weight × (touch + wastage) × rate a gram of fine (weight × rate on an imitation metal). Leave both blank for price on request.</p></div>
  <div class="grid gap-3">
   {#each rows as r,i (i)}{@const unit=unitPaise(toVariant(r))}<div class="grid gap-2 rounded-lg border p-3">
    <div class="flex items-center gap-2"><Input class="flex-1 font-medium" aria-label={`Variant ${i+1} name`} maxlength={80} placeholder="92.5 touch · 10 g" bind:value={r.name}/>
     <Button type="button" size="icon" variant="ghost" class="text-destructive" aria-label="Remove variant" disabled={rows.length<2} onclick={()=>rows.splice(i,1)}><Trash2/></Button></div>
    <div class="grid grid-cols-2 gap-2 sm:grid-cols-3 lg:grid-cols-6">
     <label class="field"><span class="label text-xs">Touch (%)</span><Input type="number" min="0" max="100" step="0.01" bind:value={r.touch}/></label>
     <label class="field"><span class="label text-xs">Wastage (%)</span><Input type="number" min="0" max="100" step="0.01" bind:value={r.wastage}/></label>
     <label class="field"><span class="label text-xs">Rate (₹ / g)</span><Input type="number" min="0" step="0.01" bind:value={r.rate}/></label>
     <label class="field"><span class="label text-xs">Weight a piece (g)</span><Input type="number" min="0" step="0.001" bind:value={r.weight}/></label>
     <label class="field"><span class="label text-xs">Price a piece (₹)</span><Input type="number" min="0" step="0.01" placeholder="Worked out" bind:value={r.price}/></label>
     <label class="field"><span class="label text-xs">Least order</span><Input type="number" min="0" step="1" placeholder="1" bind:value={r.minQty}/></label>
    </div>
    <div class="flex flex-wrap items-center justify-between gap-2 text-sm"><label class="inline-flex items-center gap-2"><input type="checkbox" bind:checked={r.inStock}/>In stock (else made to order)</label><span class="tabular-nums">A piece: <span class="font-semibold">{unit?money(unit):'on request'}</span></span></div>
   </div>{/each}
  </div>
  {#if rows.length<20}<Button type="button" variant="outline" class="justify-self-start" onclick={()=>rows.push(toRow(blankVariant()))}><Plus data-icon="inline-start"/>Add a variant</Button>{/if}
 </section>

 <label class="flex items-center gap-2 rounded-lg border p-3 text-sm"><input type="checkbox" bind:checked={active}/><span><span class="font-medium">On the shop</span><span class="label"> · untick to keep it paused, seen only by you</span></span></label>
 {/if}
</form>
