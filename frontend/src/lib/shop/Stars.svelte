<script lang="ts">
 import { Star } from '@lucide/svelte';
 // Stars shown (value, out of 5, halves round to the nearer), or picked when pick is given.
 let {value=0,size='size-4',pick}:{value?:number;size?:string;pick?:(n:number)=>void}=$props();
 let hover=$state(0);
 let shown=$derived(hover||Math.round(value));
</script>
<span class="inline-flex items-center gap-0.5" role={pick?'radiogroup':'img'} aria-label={pick?'Your rating':`${value.toFixed(1)} of 5 stars`}>
 {#each [1,2,3,4,5] as n (n)}
  {#if pick}<button type="button" role="radio" aria-checked={Math.round(value)===n} aria-label={`${n} star${n===1?'':'s'}`} class="rounded p-0.5 focus-visible:outline-2" onmouseenter={()=>hover=n} onmouseleave={()=>hover=0} onclick={()=>pick?.(n)}><Star class={[size,n<=shown?'fill-amber-400 text-amber-500':'text-muted-foreground/40']}/></button>
  {:else}<Star class={[size,n<=shown?'fill-amber-400 text-amber-500':'text-muted-foreground/30']}/>{/if}
 {/each}
</span>
