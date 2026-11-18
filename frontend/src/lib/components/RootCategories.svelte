<script lang="ts">
 import { ArrowDown, ArrowUp, Plus, Save, Trash2, Undo2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Root console → Categories: AnnexOne's one list of product categories, for every company's products and the AnnexOne Shop. Only root
 // changes it (the API checks). A category taken off stays on the products that have it until they are edited.
 let {store,locked}:{store:WorkspaceStore;locked:(e:unknown)=>boolean}=$props();
 let rows=$state<string[]>([...store.categories]);let fresh=$state('');let busy=$state(false);
 let changed=$derived(rows.join('\n')!==store.categories.join('\n'));
 function add(e?:SubmitEvent){e?.preventDefault();const name=fresh.trim().replace(/\s+/g,' ');if(!name)return;if(rows.some(r=>r.toLowerCase()===name.toLowerCase())){toast.error(`${name} is already on the list`);return}rows.push(name);fresh=''}
 function move(i:number,by:number){const j=i+by;if(j<0||j>=rows.length)return;[rows[i],rows[j]]=[rows[j],rows[i]]}
 async function save(){busy=true;try{const reply=await store.saveCategories(rows.map(r=>r.trim()).filter(Boolean));rows=[...store.categories];toast.success(reply.message)}catch(e){if(!locked(e))toast.error((e as Error).message)}finally{busy=false}}
</script>

<section class="grid max-w-2xl gap-4 rounded-lg border p-4 sm:p-5">
 <div><h3 class="font-semibold">Product categories</h3><p class="label">Every company picks its products' categories from this list, in this order, and the AnnexOne Shop files listings under it. Names keep the spelling typed here.</p></div>
 <ul class="grid gap-2">
  {#each rows as _,i (i)}<li class="flex items-center gap-2">
   <span class="label w-6 text-right tabular-nums">{i+1}</span>
   <Input class="flex-1" aria-label={`Category ${i+1}`} maxlength={80} bind:value={rows[i]}/>
   <Button size="icon" variant="ghost" aria-label="Move up" disabled={i===0} onclick={()=>move(i,-1)}><ArrowUp/></Button>
   <Button size="icon" variant="ghost" aria-label="Move down" disabled={i===rows.length-1} onclick={()=>move(i,1)}><ArrowDown/></Button>
   <Button size="icon" variant="ghost" class="text-destructive" aria-label={`Remove ${rows[i]}`} disabled={rows.length<2} onclick={()=>rows.splice(i,1)}><Trash2/></Button>
  </li>{/each}
 </ul>
 <form class="flex gap-2" onsubmit={add}><Input class="flex-1" aria-label="New category" maxlength={80} placeholder="New category, such as Payal" bind:value={fresh}/><Button type="submit" variant="outline" disabled={!fresh.trim()}><Plus data-icon="inline-start"/>Add</Button></form>
 <div class="flex flex-wrap gap-2"><Button disabled={busy||!changed} onclick={save}><Save data-icon="inline-start"/>{busy?'Saving…':'Save categories'}</Button>{#if changed}<Button variant="ghost" onclick={()=>rows=[...store.categories]}><Undo2 data-icon="inline-start"/>Undo changes</Button>{/if}</div>
</section>
