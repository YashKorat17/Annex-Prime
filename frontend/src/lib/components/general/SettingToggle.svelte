<script lang="ts">
 import { tick, type Snippet } from 'svelte';
 import { Switch } from '$lib/components/ui/switch';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { cn } from '$lib/utils';
 // A setting that is on or off: shadcn's Switch, or its Checkbox (box) for one choice of a set. Settings save on the change event
 // their fieldset hears (autosave.ts); a native checkbox fires one and these do not, so flipping one fires it, after the value is set.
 let {checked=$bindable(false),disabled=false,box=false,hint='',class:className='',onCheckedChange,children}:{checked?:boolean;disabled?:boolean;box?:boolean;hint?:string;class?:string;onCheckedChange?:(on:boolean)=>void;children:Snippet}=$props();
 let el=$state<HTMLLabelElement>();
 async function flipped(on:boolean){onCheckedChange?.(on);await tick();el?.dispatchEvent(new Event('change',{bubbles:true}))}
</script>

<label bind:this={el} class={cn('flex cursor-pointer items-start gap-3 has-[[data-disabled]]:cursor-not-allowed has-[[data-disabled]]:opacity-60',className)}>
 {#if box}<Checkbox bind:checked {disabled} onCheckedChange={flipped} class="mt-0.5"/>{:else}<Switch bind:checked {disabled} onCheckedChange={flipped} class="mt-0.5"/>{/if}
 <span class="grid gap-0.5 leading-snug">{@render children()}{#if hint}<span class="label">{hint}</span>{/if}</span>
</label>
