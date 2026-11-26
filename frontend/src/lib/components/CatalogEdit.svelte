<script lang="ts">
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import type { BulkEdit, ERPRecord } from '$lib/types';
 // Change catalog: many products at once made public (on every shopping link's site) or not, and on the AnnexMart profile or
 // not. "Leave as it is" keeps each product's own choice.
 let {open=$bindable(),rows,save}:{open:boolean;rows:ERPRecord[];save:(edit:BulkEdit)=>Promise<{message:string}>}=$props();
 let pub=$state('');let profile=$state('');let busy=$state(false);let error=$state('');
 let publicNow=$derived(rows.filter(r=>!r.sell?.noLinks).length);let profileNow=$derived(rows.filter(r=>r.onProfile).length);
 async function apply(e:SubmitEvent){e.preventDefault();error='';
  const edit:BulkEdit={ids:rows.map(r=>r.id)};
  if(pub)edit.public=pub==='on';
  if(profile)edit.onProfile=profile==='on';
  if(!pub&&!profile){error='Choose a change.';return}
  busy=true;try{toast.success((await save(edit)).message);open=false}catch(err){error=(err as Error).message}finally{busy=false}}
</script>
<Dialog.Root bind:open><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Change catalog of {rows.length} product{rows.length===1?'':'s'}</Dialog.Title><Dialog.Description>{publicNow} public now · {profileNow} on your AnnexMart profile.</Dialog.Description></Dialog.Header>
 <form class="grid gap-4" onsubmit={apply}>
  {#snippet pick(label:string,_name:string,choices:string[][],value:string,set:(v:string)=>void)}
   <div class="field"><span class="label">{label}</span><ToggleGroup.Root type="single" variant="outline" size="sm" {value} onValueChange={v=>{if(v!==undefined)set(v)}} aria-label={label}>{#each choices as [v,text] (v)}<ToggleGroup.Item value={v} class="px-3">{text}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
  {/snippet}
  {@render pick("Public product: shopping links' sites list it",'pub',[['','Leave as it is'],['on','Public'],['off','Not public']],pub,v=>pub=v)}
  {@render pick('Show on my AnnexMart profile','profile',[['','Leave as it is'],['on','Show'],['off','Hide']],profile,v=>profile=v)}
  {#if error}<p class="text-destructive">{error}</p>{/if}
  <div class="flex justify-end gap-2"><Button type="button" variant="ghost" onclick={()=>open=false}>Cancel</Button><Button type="submit" disabled={busy}>{busy?'Saving…':`Save ${rows.length} product${rows.length===1?'':'s'}`}</Button></div>
 </form>
</Dialog.Content></Dialog.Root>
