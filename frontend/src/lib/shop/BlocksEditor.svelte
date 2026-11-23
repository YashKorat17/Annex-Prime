<script lang="ts">
 import { ArrowDown, ArrowUp, Image as ImageIcon, ImagePlus, LoaderCircle, Text, Trash2, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Textarea } from '$lib/components/ui/textarea';
 import type { Block } from './types';
 // A description in parts, as a listing on the AnnexOne Shop has it and a product's Links & Shop: plain text, or text beside a photo.
 // src shows a photo; upload puts one up and gives its ID (the shop's photos for a listing, the company's for a product).
 // uploading counts photos going up, so the form can wait for them.
 let {blocks=$bindable(),src,upload,uploading=$bindable(0)}:{blocks:Block[];src:(id:string,small?:boolean)=>string;upload:(file:File)=>Promise<string>;uploading?:number}=$props();
 async function blockPhoto(e:Event,b:Block){const input=e.currentTarget as HTMLInputElement;const file=input.files?.[0];if(!file)return;uploading++;try{b.image=await upload(file)}catch(err){toast.error((err as Error).message)}finally{uploading--;input.value=''}}
 function moveBlock(i:number,by:number){const j=i+by;if(j<0||j>=blocks.length)return;const [b]=blocks.splice(i,1);blocks.splice(j,0,b)}
 import { toast } from 'svelte-sonner';
</script>
 <section class="form-card grid gap-3">
  <div><h3 class="font-semibold">Description</h3><p class="label text-xs">Write it in parts: plain text, or text beside a photo (a close-up of the design, the clasp, the packing).</p></div>
  {#each blocks as b,i (i)}<div class="grid gap-2 rounded-lg border p-3">
   <div class="flex items-center gap-1"><span class="label mr-auto inline-flex items-center gap-1.5 text-xs">{#if b.image!==undefined}<ImageIcon class="size-3.5"/>Text with photo{:else}<Text class="size-3.5"/>Text{/if}</span>
    <Button type="button" size="icon" variant="ghost" aria-label="Move up" disabled={i===0} onclick={()=>moveBlock(i,-1)}><ArrowUp/></Button>
    <Button type="button" size="icon" variant="ghost" aria-label="Move down" disabled={i===blocks.length-1} onclick={()=>moveBlock(i,1)}><ArrowDown/></Button>
    <Button type="button" size="icon" variant="ghost" class="text-destructive" aria-label="Remove this part" onclick={()=>blocks.splice(i,1)}><Trash2/></Button></div>
   <div class={['grid gap-3',b.image!==undefined&&'sm:grid-cols-[10rem_minmax(0,1fr)]']}>
    {#if b.image!==undefined}{#if b.image}<div class="relative aspect-square overflow-hidden rounded-lg border"><img src={src(b.image,true)} alt="" class="size-full object-cover"/><button type="button" class="absolute top-1 right-1 grid size-6 place-items-center rounded bg-white/90 text-destructive shadow" aria-label="Remove photo" onclick={()=>b.image=''}><X class="size-3.5"/></button></div>
     {:else}<label class="grid aspect-square cursor-pointer place-items-center rounded-lg border border-dashed text-sm text-muted-foreground hover:bg-muted"><span class="grid justify-items-center gap-1">{#if uploading}<LoaderCircle class="size-5 animate-spin"/>{:else}<ImagePlus class="size-5"/>{/if}Add a photo</span><input class="sr-only" type="file" accept="image/jpeg,image/png,image/webp" onchange={e=>blockPhoto(e,b)} disabled={uploading>0}/></label>{/if}{/if}
    <Textarea aria-label={`Description part ${i+1}`} maxlength={2000} rows={b.image!==undefined?6:4} placeholder="Design, finish, sizes, making time, packing…" bind:value={b.text}/>
   </div>
  </div>{/each}
  {#if blocks.length<20}<div class="flex flex-wrap gap-2"><Button type="button" variant="outline" size="sm" onclick={()=>blocks.push({text:''})}><Text data-icon="inline-start"/>Add text</Button><Button type="button" variant="outline" size="sm" onclick={()=>blocks.push({text:'',image:''})}><ImageIcon data-icon="inline-start"/>Add text with photo</Button></div>{/if}
 </section>

