<script lang="ts">
 import { Globe, Lock } from '@lucide/svelte';
 import * as RadioGroup from '$lib/components/ui/radio-group';
 // Whether what is being uploaded is private or public, chosen before it goes up, so it is never open for a moment. closed: the folder it
 // goes in is private, which decides for all in it. boss: the owner, who sees every file anyway; nobody else sees one they were not given,
 // by its folder or by itself, so public means open to who has the folder.
 let {hide=$bindable(false),closed=false,boss=false,disabled=false}:{hide?:boolean;closed?:boolean;boss?:boolean;disabled?:boolean}=$props();
 let offers=$derived([['public','Public',boss?'You, and the people you gave its folder to':'The owner, and the people who have its folder',Globe],['private','Private',boss?'Only you, and the people you name on it':'Only you and the owner',Lock]] as const);
</script>

<div class="grid gap-1.5"><span class="label">Who sees it</span>
 {#if closed}<p class="flex items-center gap-2 rounded-md border px-3 py-2.5 text-sm"><Lock class="size-4 shrink-0"/>This folder is private, and so is everything in it.</p>
 {:else}<RadioGroup.Root class="grid gap-2 sm:grid-cols-2" value={hide?'private':'public'} onValueChange={v=>hide=v==='private'} {disabled} aria-label="Who sees it">
  {#each offers as [value,name,about,Icon] (value)}<label class={['hover:bg-muted/50 flex cursor-pointer items-start gap-2.5 rounded-md border px-3 py-2.5',(value==='private')===hide&&'border-foreground']}><RadioGroup.Item {value} class="mt-0.5"/><span class="min-w-0"><span class="flex items-center gap-1.5 font-medium"><Icon class="size-3.5"/>{name}</span><span class="label block text-xs">{about}</span></span></label>{/each}
 </RadioGroup.Root>{/if}</div>
