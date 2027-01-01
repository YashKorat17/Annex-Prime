<script lang="ts">
 import { untrack } from 'svelte';
 import { ArrowRight, Package, ReceiptText, TriangleAlert, UserRound, Warehouse } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import { checkTouches, type TouchAnswer, type TouchCheck, type TouchEffect, type TouchPick } from '$lib/touch.svelte';
 import { grams, money, owed, percent, signedGrams, statusLabels } from '$lib/types';
 // What a purity changes once it is saved, and where: the invoice, the party's balance, the stock, the racks and the partner's commission.
 // The API works it out by entering it for real and taking it back (check_answers), so this says what saving does.
 // rows: the answers, as they would be saved. ready: the person has it in front of them, and nothing of it would be refused.
 let {rows,pick='avg',now=false,ready=$bindable(false)}:{rows:TouchAnswer[];pick?:TouchPick;now?:boolean;ready?:boolean}=$props();
 let checks=$state.raw<TouchCheck[]>();let error=$state('');let again=$state(0);let turn=0;
 // Asked again a moment after something else is typed; only the last question's answer is drawn.
 let asks=$derived(JSON.stringify([rows,pick,now]));
 $effect(()=>{void asks;void again;const mine=++turn;ready=false;error='';
  const wait=setTimeout(()=>{const [ask,p,n]=JSON.parse(asks) as [TouchAnswer[],TouchPick,boolean];
   if(!ask.length){checks=undefined;return}
   checkTouches(ask,p,n).then(r=>{if(mine!==turn)return;checks=r;ready=r.some(x=>!x.error)},e=>{if(mine===turn)error=(e as Error).message})},untrack(()=>checks)?300:0);
  return()=>clearTimeout(wait)});
 const icons={invoices:ReceiptText,customers:UserRound,products:Package,racks:Warehouse,works:UserRound,employees:UserRound};
 // With several invoices one party or product may be in more than one, each worked out by itself: then only the difference is true of all.
 let alone=$derived(checks?.length===1);
 type Row=TouchEffect['rows'][number];
 const say=(kind:TouchEffect['kind'],r:Row,v:number|string)=>r.unit==='status'?statusLabels[v]??String(v):r.unit==='bps'?(v?percent(Number(v)):'No purity'):kind==='customers'||kind==='employees'?owed(Number(v),r.unit==='mg'?grams:money):r.unit==='mg'?grams(Number(v)):money(Number(v));
 const diff=(r:Row)=>{const d=Number(r.to)-Number(r.from);return r.unit==='mg'?signedGrams(d):`${d>0?'+':'−'}${money(Math.abs(d))}`};
 const absolute=(r:Row)=>alone||r.unit==='bps'||r.unit==='status';
</script>

<section class="grid gap-3 rounded-lg border border-amber-500/40 bg-amber-500/10 p-3.5" aria-label="What this changes" aria-busy={!checks&&!error}>
 <h3 class="flex items-center gap-2 font-medium text-amber-800"><TriangleAlert class="size-4 shrink-0"/>What this changes</h3>
 {#if error}<div class="flex flex-wrap items-center gap-2 text-sm"><p class="text-destructive" role="alert">{error}</p><Button type="button" size="sm" variant="outline" onclick={()=>again++}>Try again</Button></div>
 {:else if !checks}{#if rows.length}<Skeleton class="h-16 w-full"/>{:else}<p class="label">Type the purity to see it.</p>{/if}
 {:else}<div class={['grid gap-3 transition-opacity',!ready&&checks.some(x=>!x.error)&&'opacity-50']}>{#each checks as c (c.invoiceId)}
  <div class="grid gap-2">
   {#if !alone}<p class="font-medium" translate="no">{[c.code||c.name,c.customerName].filter(Boolean).join(' · ')||'Invoice'}</p>{/if}
   {#if c.error}<p class="text-sm text-destructive" role="alert">This will be refused: {c.error}</p>{/if}
   {#if c.effects?.length}<ul class="grid gap-2">{#each c.effects as e (e.kind+e.id)}{const Icon=$derived(icons[e.kind])}
    <li class="flex items-start gap-2 text-sm"><Icon class="mt-0.5 size-4 shrink-0 text-muted-foreground"/><div class="grid min-w-0 flex-1 gap-0.5"><span class="truncate font-medium" translate="no">{e.name}</span>
     {#each e.rows as r,i (i)}<div class="flex flex-wrap items-baseline justify-between gap-x-3 tabular-nums"><span class="label min-w-0"><span>{r.label}</span>{#if r.touchBps}{' '}{percent(r.touchBps)}{/if}{#if r.of&&(e.kind!=='invoices'||e.rows.filter(x=>x.label===r.label).length>1)} · <span translate="no">{r.of}</span>{/if}</span>
      {#if absolute(r)}<span class="inline-flex flex-wrap items-baseline gap-1.5"><span class="text-muted-foreground">{say(e.kind,r,r.from)}</span><ArrowRight class="size-3 self-center text-muted-foreground"/><span class="font-medium">{say(e.kind,r,r.to)}</span></span>{:else}<span class="font-medium">{diff(r)}</span>{/if}</div>{/each}</div></li>{/each}</ul>
   {:else if !c.error}<p class="text-sm">Nothing but the sample itself.</p>{/if}
   {#each c.words??[] as w}<p class="flex items-start gap-2 text-sm text-amber-800"><TriangleAlert class="mt-0.5 size-4 shrink-0"/>{w}</p>{/each}
   {#if c.confirms}<p class="text-sm">The invoice has no more purities to wait for and is confirmed by this: its stock and balance are posted.</p>{:else if c.code&&!c.posted&&!c.error}<p class="label">The invoice is Pending, so no stock or balance moves yet.</p>{/if}
   {#if c.shared}<p class="text-sm">The other business on AnnexOne gets the corrected invoice.</p>{/if}
  </div>{/each}</div>{/if}
</section>
