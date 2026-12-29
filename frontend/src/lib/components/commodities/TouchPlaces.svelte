<script lang="ts">
 import { onMount } from 'svelte';
 import { MapPin, Phone, Plus } from '@lucide/svelte';
 import { Input } from '$lib/components/ui/input';
 import { callPlace, needPlaces, touchPlaces } from '$lib/touch.svelte';
 import TouchPlaceForm from './TouchPlaceForm.svelte';
 // Which place samples are given to, where they are given (TouchGive, TouchAdd): every place with its location, and a new one is added
 // right here with its number and location. A long list is searched; what was typed and not found is the new place's name.
 let {place=$bindable('')}:{place?:string}=$props();
 let find=$state('');let adding=$state(false);let failed=$state('');
 // Asked for as the window opens: a company's only place is chosen by itself, and one that has none yet adds its first.
 onMount(()=>{void needPlaces().then(()=>{const all=touchPlaces.open;if(!all.length)adding=true;else if(!all.some(p=>p.id===place))place=all.length===1?all[0].id:''}).catch(e=>{failed=(e as Error).message})});
 let words=$derived(find.trim().toLowerCase());
 let places=$derived(touchPlaces.open.filter(p=>!words||`${p.name} ${p.location??''}`.toLowerCase().includes(words)||p.id===place));
 let chosen=$derived(touchPlaces.open.find(p=>p.id===place));
</script>

<section class="grid gap-2.5" aria-label="Purity place">
 <h3 class="font-medium">Given to</h3>
 {#if touchPlaces.open.length>8}<Input class="max-w-sm" type="search" aria-label="Find a purity place" placeholder="Find a place" autocomplete="off" bind:value={find} onkeydown={e=>{if(e.key==='Enter'){e.preventDefault();if(words&&places.length)place=places[0].id}}}/>{/if}
 <div class="flex max-h-44 flex-wrap gap-1.5 overflow-y-auto" role="radiogroup" aria-label="Purity place">
  {#each places as p (p.id)}<button type="button" role="radio" aria-checked={place===p.id} class={['press grid max-w-56 content-center rounded-md border px-3 py-1.5 text-left text-sm font-medium pointer-coarse:py-2',place===p.id?'border-primary bg-primary text-primary-foreground':'bg-background hover:bg-muted']} onclick={()=>place=p.id}><span class="truncate" translate="no">{p.name}</span>{#if p.location}<span class="truncate text-xs font-normal opacity-70" translate="no">{p.location}</span>{/if}</button>{/each}
  {#if !adding}<button type="button" class="press inline-flex items-center gap-1.5 rounded-md border border-dashed px-3 py-1.5 text-sm font-medium text-muted-foreground hover:bg-muted pointer-coarse:py-2" onclick={()=>adding=true}><Plus class="size-4"/>Add place</button>{/if}
 </div>
 {#if adding}<TouchPlaceForm name={places.length?'':find} done={p=>{adding=false;if(p){place=p.id;find=''}}}/>{/if}
 {#if chosen&&(chosen.phone||chosen.location)}<p class="label flex flex-wrap gap-x-4 gap-y-1">{#if chosen.phone}<a class="inline-flex items-center gap-1.5 hover:underline" href={callPlace(chosen.phone)} translate="no"><Phone class="size-3.5"/>{chosen.phone}</a>{/if}{#if chosen.location}<span class="inline-flex min-w-0 items-center gap-1.5" translate="no"><MapPin class="size-3.5 shrink-0"/>{chosen.location}</span>{/if}</p>{/if}
 {#if failed}<p class="text-destructive text-sm" role="alert">{failed}</p>{/if}
</section>
