<script lang="ts">
 import { untrack } from 'svelte';
 import { ArrowDown, ArrowUp, Plus, Save, Trash2, Undo2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Settings → Metal and weights → Product categories: the company's own list, in its order. A category typed on a product joins it by
 // itself; here they are renamed, ordered, added and removed (write access to products; the API checks). A category taken off stays on
 // the products that have it until they are edited.
 let {store,canEdit=true}:{store:WorkspaceStore;canEdit?:boolean}=$props();
 let rows=$state<string[]>(untrack(()=>[...store.categories]));let fresh=$state('');let busy=$state(false);
 let changed=$derived(rows.join('\n')!==store.categories.join('\n'));
 function add(e?:SubmitEvent){e?.preventDefault();const name=fresh.trim().replace(/\s+/g,' ');if(!name)return;if(rows.some(r=>r.toLowerCase()===name.toLowerCase())){toast.error(`${name} is already on the list`);return}rows.push(name);fresh=''}
 function move(i:number,by:number){const j=i+by;if(j<0||j>=rows.length)return;[rows[i],rows[j]]=[rows[j],rows[i]]}
 async function save(){busy=true;try{const reply=await store.saveCategories(rows.map(r=>r.trim()).filter(Boolean));rows=[...store.categories];toast.success(reply.message)}catch(e){toast.error((e as Error).message)}finally{busy=false}}
</script>

<!-- Its own saves: changes here do not reach the settings around it. -->
<fieldset class="grid max-w-2xl gap-4" disabled={!canEdit} onchange={e=>e.stopPropagation()}>
 <ul class="grid gap-2">
  {#each rows as _,i (i)}<li class="flex items-center gap-2">
   <span class="label w-6 text-right tabular-nums">{i+1}</span>
   <Input class="flex-1" aria-label={`Category ${i+1}`} maxlength={80} bind:value={rows[i]}/>
   <Button size="icon" variant="ghost" aria-label="Move up" disabled={i===0} onclick={()=>move(i,-1)}><ArrowUp/></Button>
   <Button size="icon" variant="ghost" aria-label="Move down" disabled={i===rows.length-1} onclick={()=>move(i,1)}><ArrowDown/></Button>
   <Button size="icon" variant="ghost" class="text-destructive" aria-label={`Remove ${rows[i]}`} onclick={()=>rows.splice(i,1)}><Trash2/></Button>
  </li>{/each}
 </ul>
 <form class="flex gap-2" onsubmit={add}><Input class="flex-1" aria-label="New category" maxlength={80} placeholder="New category, such as Payal" bind:value={fresh}/><Button type="submit" variant="outline" disabled={!fresh.trim()}><Plus data-icon="inline-start"/>Add</Button></form>
 <div class="flex flex-wrap gap-2"><Button disabled={busy||!changed} onclick={save}><Save data-icon="inline-start"/>{busy?'Saving…':'Save categories'}</Button>{#if changed}<Button variant="ghost" onclick={()=>rows=[...store.categories]}><Undo2 data-icon="inline-start"/>Undo changes</Button>{/if}</div>
{#if !rows.length}<p class="label">No categories yet. Add them here, or type a new one on a product.</p>{/if}
</fieldset>
