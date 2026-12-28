<script lang="ts">
 import { Handshake } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import * as Dialog from '$lib/components/ui/dialog';
 import { grams, kindLabels, money, owed, settleKinds, type ERPRecord, type Kind } from '$lib/types';
 // Settlement: the closing balance becomes the opening one, and the documents behind it leave the lists for Settled data.
 // docs: how many documents of each kind it closes, counted by the page that opens it.
 let {open=$bindable(),party,docs,settle}:{open:boolean;party:ERPRecord;docs?:Partial<Record<Kind,number>>;settle:(party:ERPRecord)=>Promise<unknown>}=$props();
 let names=$derived(settleKinds[party.kind]??[]);
 let total=$derived(names.reduce((n,k)=>n+(docs?.[k]??0),0));
 let counts=$derived(names.map(k=>`${docs?.[k]??0} ${kindLabels[k].many.toLowerCase()}`).join(' and '));
 // A customer's amount is carried metal by metal; fine/weight is carried metal by metal for customers and employees.
 let carried=$derived<[string,string][]>([...(party.kind==='customers'?Object.entries(party.closingAmounts??{}).filter(([,v])=>v).map(([m,v])=>[`Amount ${m.toLowerCase()}`,owed(v,money)] as [string,string]):[['Amount',owed(party.closingPaise,money)] as [string,string]]),...([...(party.closingFineGoldMg?[['Weight gold',owed(party.closingFineGoldMg,grams)]]:[]),...(party.closingFineSilverMg?[['Weight silver',owed(party.closingFineSilverMg,grams)]]:[]),...Object.entries(party.closingFine??{}).map(([m,mg])=>[`Weight ${m.toLowerCase()}`,owed(mg,grams)])] as [string,string][])]);
 let busy=$state(false);let error=$state('');
 async function confirm(){busy=true;error='';try{await settle(party);open=false}catch(e){error=(e as Error).message}finally{busy=false}}
</script>
<Dialog.Root bind:open><Dialog.Content class="sm:max-w-md"><Dialog.Header><Dialog.Title>Settle {party.name}?</Dialog.Title><Dialog.Description>{counts} leave the lists and stay stored under Settled data, where they open as PDFs. They can no longer be edited. Stock and metal stock do not change.</Dialog.Description></Dialog.Header>
 <div class="grid gap-1.5"><span class="label">Closing balance, which becomes the opening balance</span>
  <dl class="grid gap-1.5 rounded-md bg-muted px-3 py-2.5">{#each carried as [label,value] (label)}<div class="sum-row"><dt>{label}</dt><dd>{value}</dd></div>{/each}</dl></div>
 {#if !total}<p class="label">Nothing to settle: no {names.join(' or ')} since the last settlement.</p>{/if}
 {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
 <div class="flex justify-end gap-2"><Button variant="ghost" onclick={()=>open=false}>Keep</Button><Button disabled={busy||!total} onclick={confirm}><Handshake data-icon="inline-start"/>{busy?'Settling…':'Settle'}</Button></div>
</Dialog.Content></Dialog.Root>
