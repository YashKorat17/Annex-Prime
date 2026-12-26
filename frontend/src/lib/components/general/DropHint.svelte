<script lang="ts">
 import { FolderInput, Upload } from '@lucide/svelte';
 import { many, type FilePicks } from '$lib/filepicks.svelte';
 // What letting go would do, said in one place at the foot of the page while something is dragged over it: files from the computer (files,
 // held over the page itself) or tiles of the page. Nothing is covered, so the folders stay in sight to aim at; the one held over turns
 // black. into: the folder that is open, which takes what is let go beside the folders in it.
 let {picks,files=false,into=''}:{picks:FilePicks;files?:boolean;into?:string}=$props();
 let moving=$derived(picks.dragged.length),name=$derived(picks.over?.name??(moving?'':into));
</script>

{#if moving||files||picks.over}
 {#if files&&!picks.over}<div class="border-foreground pointer-events-none absolute -inset-2 z-10 min-h-[60vh] rounded-xl border-2 border-dashed"></div>{/if}
 <div class="pointer-events-none fixed inset-x-0 bottom-[calc(var(--tabbar-h)+1rem)] z-50 flex justify-center px-4 lg:bottom-6" role="status">
  <p class={['flex max-w-full min-w-0 items-center gap-2 rounded-full border px-5 py-3 text-base font-medium shadow-lg',picks.over||files?'border-black bg-black text-white':'bg-white']}>
   {#if moving}<FolderInput class="size-5 shrink-0"/>{:else}<Upload class="size-5 shrink-0"/>{/if}
   {#if name}<span class="flex min-w-0 gap-1.5"><span class="shrink-0">{moving?`Move ${many(moving)} to`:'Upload to'}</span><span class="truncate" translate="no">{name}</span></span>
   {:else}<span>{moving?`Drop on a folder to move ${many(moving)}`:'Drop to upload'}</span>{/if}
  </p>
 </div>
{/if}
