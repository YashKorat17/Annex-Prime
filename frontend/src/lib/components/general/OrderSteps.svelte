<script lang="ts">
 import { Check, CircleX } from '@lucide/svelte';
 // How far an order has got, on its page: accepted (open), in progress, ready, completed, and invoiced once Convert to invoice
 // made its bill. The buttons under the order move it on.
 let {status,invoiced=false}:{status:string;invoiced?:boolean}=$props();
 const steps=[['open','Accepted'],['in_progress','In progress'],['ready','Ready'],['completed','Completed'],['invoiced','Invoiced']];
 let at=$derived(invoiced?4:steps.findIndex(([s])=>s===status));
</script>

{#if status==='cancelled'}<p class="flex items-center gap-2 rounded-md bg-muted px-3 py-2 text-sm"><CircleX class="size-4"/>This order was cancelled.</p>
{:else}<ol class="no-scrollbar flex items-center overflow-x-auto rounded-2xl border bg-white px-3 py-3" aria-label="Order steps">
 {#each steps as [key,label],i (key)}
  <li class={['flex shrink-0 items-center',i<steps.length-1&&'flex-1']} aria-current={i===at?'step':undefined}>
   <span class="flex items-center gap-2"><span class={['grid size-7 shrink-0 place-items-center rounded-full border text-xs transition-colors',i<at||(i===at&&i===4)?'border-black bg-black text-white':i===at?'border-black ring-4 ring-black/10':'text-muted-foreground']}>{#if i<at||(i===at&&i===4)}<Check class="size-3.5"/>{:else}{i+1}{/if}</span><span class={['text-sm whitespace-nowrap',i===at?'font-semibold':i>at?'text-muted-foreground':'','max-md:hidden',i===at&&'max-md:inline']}>{label}</span></span>
   {#if i<steps.length-1}<span class="mx-2 h-0.5 min-w-4 flex-1 rounded-full bg-muted" aria-hidden="true"><span class={['block h-full rounded-full bg-black transition-all duration-500',i<at?'w-full':'w-0']}></span></span>{/if}
  </li>
 {/each}
</ol>{/if}
