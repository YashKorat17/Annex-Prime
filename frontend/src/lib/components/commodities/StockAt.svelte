<script lang="ts">
 import { Input } from '$lib/components/ui/input';
 import { stockWith, type StockTyped } from '$lib/touch.svelte';
 // What stock keeps goods at whose purity was found: some points above or below it, or a purity of its own. The two boxes say the same thing,
 // so typing in one shows it in the other. Nothing else takes the points: 54.26 with 0.50 is 54.76 in stock.
 // found: the purity found, 0 while there is none. kept: what stock keeps them at while nothing is typed (keptAt). name: whose boxes they are,
 // for who hears the page. why: what the boxes wait for.
 let {found,kept,typed=$bindable(),name='',why='Type the purity first',big=false,onkeydown}:{found:number;kept:number;typed?:StockTyped;name?:string;why?:string;big?:boolean;onkeydown?:(e:KeyboardEvent)=>void}=$props();
 let at=$derived(stockWith(found,kept,typed));
 const box=$derived(big?'h-11 text-right text-lg tabular-nums':'text-right tabular-nums');
</script>

<label class="field min-w-0"><span class="label truncate">Stock + / − (%)</span><Input aria-label={name?`Points for stock of ${name}`:undefined} title={found?'Added to the purity for stock, or taken off it with a minus: 54.26 with 0.50 is in stock at 54.76':why} class={box} type="number" min="-50" max="50" step="0.01" placeholder="±0.00" enterkeyhint="next" disabled={!found} bind:value={()=>typed?.plus!==undefined?typed.plus:at&&at!==found?(at-found)/100:undefined,v=>typed={plus:v??null}} {onkeydown}/></label>
<label class="field min-w-0"><span class="label truncate">Stored in stock at (%)</span><Input aria-label={name?`Purity of ${name} in stock, in percent`:undefined} title={found?'What stock keeps the goods at; the invoice keeps its own purity':why} class={box} type="number" inputmode="decimal" min="0.01" max="100" step="0.01" placeholder="0.00" enterkeyhint="next" disabled={!found} bind:value={()=>typed?.stock===null?null:at?at/100:undefined,v=>typed={stock:v||null}} onblur={()=>{if(typed?.stock===null)typed=undefined}} {onkeydown}/></label>
