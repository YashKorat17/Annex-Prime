<script lang="ts">
 import { X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import Combobox from './Combobox.svelte';
 import type { Counted } from '$lib/storage';
 // A searchable box of the CAD Designer's own categories and no others: what a design or a die is in, or which of them a list shows.
 // Categories are made, renamed and removed in the CAD Designer (CadCategories.svelte). of names what count counts. The die form narrows
 // products by their own categories with the same box, and the choice of contacts for a .vcf file its people by their tags.
 let {categories,value=$bindable(''),label='Category',placeholder='Choose a CAD category',of=['design','designs'],onchange}:{categories:Counted[];value?:string;label?:string;placeholder?:string;of?:[string,string];onchange?:(name:string)=>void}=$props();
 let options=$derived(categories.map(c=>({value:c.name,label:c.name,hint:`${c.count} ${c.count===1?of[0]:of[1]}`,text:c.name})));
</script>

<div class="flex min-w-0 items-center gap-1" translate="no"><div class="min-w-0 flex-1"><Combobox {label} {placeholder} {options} bind:value {onchange} typed={options.some(o=>o.value===value)?'':value}/></div>
 {#if value}<Button type="button" size="icon-sm" variant="ghost" aria-label="Clear the category" title="Clear the category" onclick={()=>{value='';onchange?.('')}}><X/></Button>{/if}</div>
