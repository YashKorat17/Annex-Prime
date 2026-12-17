<script lang="ts">
 import { untrack } from 'svelte';
 import { RefreshCw } from '@lucide/svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Tabs from '$lib/components/ui/tabs';
 import { Button } from '$lib/components/ui/button';
 import { getMCXPrices, type MCXPrices } from '$lib/api';
 import McxTiles from './McxTiles.svelte';
 import LiveRates from '../site/LiveRates.svelte';
 // Alt+R on any page (for users with live rate permission and root): choose which live rate feed to view —
 // MCX Futures (Gold and Silver), Adinath Jewellers, or Pritam Bullion.
 type RateTab = 'mcx' | 'adinath' | 'pritam';
 const tabKey = 'annexone-rates-tab';
 const savedTab = (): RateTab => {
  try {
   const v = localStorage.getItem(tabKey);
   if (v === 'mcx' || v === 'adinath' || v === 'pritam') return v;
  } catch { /* no storage */ }
  return 'mcx';
 };
 let {open=$bindable(false)}:{open?:boolean}=$props();
 let tab=$state<RateTab>(savedTab());
 let mcx=$state<MCXPrices|null>(null);let busy=$state(false);let error=$state('');
 async function load(){busy=true;error='';try{mcx=(await getMCXPrices()).data}catch(e){error=(e as Error).message}finally{busy=false}}
 $effect(()=>{try{localStorage.setItem(tabKey,tab)}catch{/* no storage */}});
 $effect(()=>{if(open&&tab==='mcx')untrack(()=>void load())});
</script>

<Dialog.Root bind:open>
 <Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-3xl">
  <Dialog.Header>
   <Dialog.Title>Live rates</Dialog.Title>
   <Dialog.Description>Choose which price you want to see. Alt+R opens this on any page; Alt+Shift+G and Alt+Shift+S put the MCX Gold or Silver rate in the field you are typing in.</Dialog.Description>
  </Dialog.Header>
  <Tabs.Root bind:value={tab} class="grid gap-4">
   <Tabs.List variant="line" class="no-scrollbar h-auto w-full justify-start gap-1 overflow-x-auto overflow-y-hidden border-b bg-transparent p-0" aria-label="Which price to see">
    <Tabs.Trigger value="mcx" class="flex-none shrink-0 px-3 py-2 text-sm font-medium">MCX Futures</Tabs.Trigger>
    <Tabs.Trigger value="adinath" class="flex-none shrink-0 px-3 py-2 text-sm font-medium">Adinath Jewellers</Tabs.Trigger>
    <Tabs.Trigger value="pritam" class="flex-none shrink-0 px-3 py-2 text-sm font-medium">Pritam Bullion</Tabs.Trigger>
   </Tabs.List>
   <Tabs.Content value="mcx">
    {#if error}<p class="text-sm text-red-700" role="alert">{error}</p>
    {:else if !mcx}<p class="label py-6 text-center">Loading MCX rates…</p>
    {:else}<McxTiles {mcx} detail/>{/if}
   </Tabs.Content>
   <Tabs.Content value="adinath">
    {#if open&&tab==='adinath'}<LiveRates bullionId="adinath" compact/>{/if}
   </Tabs.Content>
   <Tabs.Content value="pritam">
    {#if open&&tab==='pritam'}<LiveRates bullionId="pritam" compact/>{/if}
   </Tabs.Content>
  </Tabs.Root>
  <Dialog.Footer>
   {#if tab==='mcx'}<Button variant="outline" disabled={busy} onclick={load}><RefreshCw data-icon="inline-start" class={busy?'animate-spin':''}/>Refresh</Button>{/if}
   <Button onclick={()=>open=false}>Close</Button>
  </Dialog.Footer>
 </Dialog.Content>
</Dialog.Root>
