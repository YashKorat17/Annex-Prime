<script lang="ts">
 import Combobox from './Combobox.svelte';
 import { indianStates, stateOf } from '$lib/types';
 // A state is picked from the list of states and union territories (indianStates), searched as it is typed; nothing else is
 // taken, and the API checks it again. name: a hidden field, for forms read with FormData. A state saved before the list (or
 // spelt another way) shows as typed with a note until one is picked; one that only differs in case is picked for it.
 let {value=$bindable(''), name, label='State', onchange}:{value?:string;name?:string;label?:string;onchange?:(value:string)=>void}=$props();
 const options=indianStates.map(x=>({value:x,label:x,text:x}));
 $effect(()=>{const known=stateOf(value);if(known&&known!==value)value=known});
 let unknown=$derived(!!value&&!stateOf(value));
</script>
<Combobox {label} placeholder="Search a state…" {options} bind:value typed={unknown?value:''} onchange={v=>onchange?.(v)}/>
{#if name}<input type="hidden" {name} {value}/>{/if}
{#if unknown}<span class="text-destructive text-xs" role="alert">“{value}” is not a state on the list: pick one.</span>{/if}
