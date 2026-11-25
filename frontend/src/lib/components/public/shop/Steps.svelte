<script lang="ts">
 import { Check, CircleCheck, CreditCard, ShoppingBag, UserRound } from '@lucide/svelte';
 // The way through an order on a shop: Add to cart, Enter details, Checkout, Order confirmed. at is the step open now (0–3);
 // the steps before it link back (hrefs, by step), the ones after it wait.
 let {at,hrefs=[]}:{at:number;hrefs?:(string|undefined)[]}=$props();
 const steps=[{label:'Add to cart',short:'Cart',icon:ShoppingBag},{label:'Enter details',short:'Details',icon:UserRound},{label:'Checkout',short:'Checkout',icon:CreditCard},{label:'Order confirmed',short:'Confirmed',icon:CircleCheck}];
</script>

<nav aria-label="Order steps" class="rounded-xl border bg-white px-3 py-3 sm:px-5">
 <ol class="flex items-center">
  {#each steps as s,i (s.label)}{@const done=i<at}{@const href=done&&at<3?hrefs[i]:undefined}
   <li class={['flex min-w-0 items-center',i<steps.length-1&&'flex-1']} aria-current={i===at?'step':undefined}>
    <svelte:element this={href?'a':'span'} {href} class={['flex min-w-0 items-center gap-2 rounded-md',href&&'hover:opacity-80']}>
     <span class={['grid size-8 shrink-0 place-items-center rounded-full border text-sm transition-colors duration-300',done?'border-black bg-black text-white':i===at?'border-black bg-white text-black ring-4 ring-black/10':'text-muted-foreground bg-white']}>{#if done}<Check class="size-4"/>{:else}{@const Icon=s.icon}<Icon class="size-4"/>{/if}</span>
     <span class={['min-w-0 truncate text-sm',i===at?'font-semibold':done?'':'text-muted-foreground','max-sm:hidden']}>{s.label}</span>
     <span class={['min-w-0 truncate text-xs sm:hidden',i===at?'font-semibold':'text-muted-foreground',i!==at&&'max-[420px]:hidden']}>{s.short}</span>
    </svelte:element>
    {#if i<steps.length-1}<span class="mx-2 h-0.5 min-w-3 flex-1 overflow-hidden rounded-full bg-muted sm:mx-3" aria-hidden="true"><span class={['block h-full bg-black transition-all duration-500',i<at?'w-full':'w-0']}></span></span>{/if}
   </li>
  {/each}
 </ol>
</nav>
