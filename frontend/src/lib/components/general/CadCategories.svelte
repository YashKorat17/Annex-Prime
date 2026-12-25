<script lang="ts">
 import { Check, Pencil, Plus, Trash2, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { api, type Reply } from '$lib/api';
 import type { Counted } from '$lib/storage';
 import { money } from '$lib/types';
 import { title } from '$lib/validate';
 // The CAD Designer's own categories: made here before a design is in them, renamed with every design they hold, and taken off once empty.
 // Each may have a price a gram: a design's finished weight at it is the cost the CAD Designer shows, and adds up.
 let {categories,onclose,onsaved}:{categories:Counted[];onclose:()=>void;onsaved:(list:Counted[])=>void}=$props();
 let name=$state('');let renaming=$state('');let to=$state('');let busy=$state(false);
 async function send(body:{name:string;to?:string;remove?:boolean;price?:number}){busy=true;try{const r=await api<Reply<Counted[]>>('/storage/cad/categories','PUT',body);onsaved(r.data);return true}catch(e){toast.error((e as Error).message);return false}finally{busy=false}}
 async function add(e:SubmitEvent){e.preventDefault();if(name.trim()&&await send({name:name.trim()}))name=''}
 async function rename(e:SubmitEvent){e.preventDefault();if(to.trim()&&(to.trim()===renaming||await send({name:renaming,to:to.trim()})))renaming=''}
 // The price is typed in rupees and kept in paise; an empty box takes it off.
 async function price(c:Counted,text:string){const paise=Math.round((Number(text)||0)*100);if(paise!==(c.pricePaise??0)&&await send({name:c.name,price:paise}))toast.success(paise?`${c.name} costs ${money(paise)} a gram`:`${c.name} has no price now`)}
</script>

<Dialog.Root bind:open={()=>true,v=>{if(!v)onclose()}}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-md"><Dialog.Header><Dialog.Title>Design categories</Dialog.Title><Dialog.Description>These are the CAD Designer's own. Renaming one renames it on every design in it; a name that is there already joins the two. The default price a gram counts the total cost of its designs from their weight.</Dialog.Description></Dialog.Header>
 <div class="grid gap-3">
  <form class="flex gap-2" onsubmit={add}><Input bind:value={name} maxlength={60} required placeholder="Ring, Pendant, Mangalsutra…" aria-label="New category" oninput={title}/><Button type="submit" disabled={busy||!name.trim()}><Plus data-icon="inline-start"/>Add</Button></form>
  <ul class="grid divide-y rounded-md border">{#each categories as c (c.name)}<li class="flex min-h-11 items-center gap-2 px-3 py-1.5">
   {#if renaming===c.name}<form class="flex min-w-0 flex-1 gap-1.5" onsubmit={rename}><Input bind:value={to} maxlength={60} required aria-label={`New name for ${c.name}`} oninput={title}/><Button type="submit" size="icon" variant="outline" disabled={busy} aria-label="Save the name"><Check/></Button><Button type="button" size="icon" variant="ghost" aria-label="Keep the old name" onclick={()=>renaming=''}><X/></Button></form>
   {:else}<span class="min-w-0 flex-1"><span class="block truncate font-medium" translate="no">{c.name}</span><span class="label block text-xs">{c.count===1?'1 design':`${c.count} designs`}</span></span>
    <span class="flex shrink-0 items-center gap-1 text-sm"><span class="label">₹</span><Input class="h-8 w-24 text-right tabular-nums" type="number" min={0} max={1000000} step="0.01" inputmode="decimal" placeholder="Price" disabled={busy} aria-label={`Default price of ${c.name}, rupees a gram`} value={c.pricePaise?c.pricePaise/100:''} onchange={e=>void price(c,e.currentTarget.value)}/><span class="label">/ g</span></span>
    <Button size="icon-sm" variant="ghost" disabled={busy} aria-label={`Rename ${c.name}`} onclick={()=>{renaming=c.name;to=c.name}}><Pencil/></Button>
    <Button size="icon-sm" variant="ghost" disabled={busy||c.count>0} title={c.count?'Give its designs another category first':undefined} aria-label={`Remove ${c.name}`} onclick={()=>void send({name:c.name,remove:true})}><Trash2/></Button>{/if}
  </li>{:else}<li class="label px-3 py-6 text-center">No categories yet. Add the kinds of jewellery you design.</li>{/each}</ul>
 </div></Dialog.Content></Dialog.Root>
