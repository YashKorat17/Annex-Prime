<script lang="ts">
 import { untrack } from 'svelte';
 import { Check } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { savePlace, type TouchPlace } from '$lib/touch.svelte';
 import { patterns, validPhone } from '$lib/validate';
 // A purity place's name, its number and where it is: a new place (name is what was typed for it so far), or one that is changed. It
 // stands inside other windows and forms, so it is no form of its own: Enter saves it.
 let {place,name='',done}:{place?:TouchPlace;name?:string;done:(saved?:TouchPlace)=>void}=$props();
 let form=$state(untrack(()=>({name:place?.name??name,phone:place?.phone??'',location:place?.location??''})));
 let busy=$state(false);let error=$state('');
 async function save(){if(busy)return;if(!form.name.trim()){error='Enter the name of the place.';return}
  if(form.phone.trim()&&!validPhone(form.phone.trim())){error='Enter a valid phone number for the place, or leave it empty.';return}
  busy=true;error='';
  try{const r=await savePlace({name:form.name.trim(),phone:form.phone.trim(),location:form.location.trim()},place?.id);toast.success(r.message);done(r.data)}
  catch(e){error=(e as Error).message}finally{busy=false}}
 const enter=(e:KeyboardEvent)=>{if(e.key==='Enter'&&e.target instanceof HTMLInputElement){e.preventDefault();void save()}};
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions (Enter in any of its fields saves the place) -->
<div class="come grid gap-3 rounded-lg border bg-muted/50 p-3 sm:grid-cols-2" role="group" aria-label={place?'Change the place':'New purity place'} onkeydown={enter}>
 <label class="field sm:col-span-2"><span class="label">Name of the place</span><Input class="bg-background" maxlength={80} autocomplete="off" autofocus bind:value={form.name}/></label>
 <label class="field"><span class="label">Number (optional)</span><Input class="bg-background" type="tel" inputmode="tel" pattern={patterns.phone} maxlength={20} autocomplete="off" placeholder="Phone number" bind:value={form.phone}/></label>
 <label class="field"><span class="label">Location (optional)</span><Input class="bg-background" maxlength={160} autocomplete="off" placeholder="Area, city or address" bind:value={form.location}/></label>
 {#if error}<p class="text-destructive text-sm sm:col-span-2" role="alert">{error}</p>{/if}
 <div class="flex justify-end gap-2 sm:col-span-2"><Button type="button" variant="ghost" size="sm" onclick={()=>done()}>Cancel</Button><Button type="button" size="sm" disabled={busy} onclick={save}><Check data-icon="inline-start"/>{busy?'Saving…':'Save place'}</Button></div>
</div>
