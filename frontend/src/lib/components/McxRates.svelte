<script lang="ts">
 import { untrack } from 'svelte';
 import { RefreshCw } from '@lucide/svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { getMCXPrices, type MCXPrices } from '$lib/api';
 import McxTiles from './McxTiles.svelte';
 // Alt+R on any page: today's MCX Gold and Silver rates, of the contract root set as the default for every company. The API
 // keeps the quotes a minute, so pressing it often costs Moneycontrol nothing; each opening asks again.
 let {open=$bindable(false)}:{open?:boolean}=$props();
 let mcx=$state<MCXPrices|null>(null);let busy=$state(false);let error=$state('');
 async function load(){busy=true;error='';try{mcx=(await getMCXPrices()).data}catch(e){error=(e as Error).message}finally{busy=false}}
 $effect(()=>{if(open)untrack(()=>void load())});
</script>

<Dialog.Root bind:open>
 <Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-2xl">
  <Dialog.Header><Dialog.Title>MCX rates</Dialog.Title><Dialog.Description>Gold futures a 10 grams and Silver a kilogram, as MCX quotes them, with the other units under each. Alt+R opens this on any page; Alt+Shift+G and Alt+Shift+S put the Gold or Silver rate in the field you are typing in.</Dialog.Description></Dialog.Header>
  {#if error}<p class="text-sm text-red-700" role="alert">{error}</p>
  {:else if !mcx}<p class="label py-6 text-center">Loading MCX rates…</p>
  {:else}<McxTiles {mcx} detail/>{/if}
  <Dialog.Footer><Button variant="outline" disabled={busy} onclick={load}><RefreshCw data-icon="inline-start" class={busy?'animate-spin':''}/>Refresh</Button><Button onclick={()=>open=false}>Close</Button></Dialog.Footer>
 </Dialog.Content>
</Dialog.Root>
