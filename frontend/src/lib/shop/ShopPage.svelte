<script lang="ts">
 import { Tabs } from 'bits-ui';
 import { Plus, ShoppingBag, Store, Tag } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import Browse from './Browse.svelte';
 import ListingCard from './ListingCard.svelte';
 import ListingForm from './ListingForm.svelte';
 import ListingView from './ListingView.svelte';
 import Orders from './Orders.svelte';
 import { myListings } from './api';
 import { count } from './format';
 import type { Listing, ShopHost } from './types';
 // The AnnexOne Shop: /shop (Browse, ?tab=selling, ?tab=buying), /shop/new, /shop/<listing> and /shop/<listing>/edit. The three tabs are a
 // segmented control that never scrolls: a bordered tab row that overflowed by its border made the row scroll up and down.
 let {host,listing,edit=false}:{host:ShopHost;listing?:string;edit?:boolean}=$props();
 const tabs=[['browse','Browse',Store],['selling','Selling',Tag],['buying','Buying',ShoppingBag]] as const;
 let tab=$derived(tabs.some(([v])=>v===host.query('tab'))?host.query('tab')!:'browse');
 let mine=$state<Listing[]>([]);let mineError=$state('');
 $effect(()=>{if(tab!=='selling'||listing||edit)return;host.news();myListings().then(x=>{mine=x;mineError=''}).catch(e=>mineError=(e as Error).message)});
</script>

{#if edit}<ListingForm {host} id={listing}/>
{:else if listing}{#key listing}<ListingView {host} id={listing}/>{/key}
{:else}
 <Tabs.Root value={tab} onValueChange={v=>host.navigate(v==='browse'?'/shop':`/shop?tab=${v}`,true)} class="grid gap-4">
  <div class="flex flex-wrap items-center justify-between gap-2">
   <Tabs.List class="inline-flex max-w-full items-center gap-1 rounded-xl bg-muted p-1" aria-label="AnnexOne Shop">
    {#each tabs as [value,label,Icon] (value)}<Tabs.Trigger {value} class="inline-flex min-w-0 items-center gap-1.5 rounded-lg px-3 py-1.5 text-sm font-medium whitespace-nowrap text-muted-foreground transition hover:text-black data-[state=active]:bg-white data-[state=active]:text-black data-[state=active]:shadow-sm dark:data-[state=active]:bg-card"><Icon class="size-4 shrink-0"/>{label}</Tabs.Trigger>{/each}
   </Tabs.List>
   {#if host.canSell}<Button size="sm" href="/shop/new"><Plus data-icon="inline-start"/>List a product</Button>{/if}
  </div>
  <Tabs.Content value="browse">{#if tab==='browse'}<Browse {host}/>{/if}</Tabs.Content>
  <Tabs.Content value="selling" class="grid gap-6">{#if tab==='selling'}
   <section class="grid gap-3">
    <div class="flex flex-wrap items-center justify-between gap-2"><h3 class="font-semibold">Your listings <span class="label font-normal">{count(mine.length,'listing')}</span></h3></div>
    {#if mineError}<p class="text-destructive" role="alert">{mineError}</p>{/if}
    {#if mine.length}<ul class="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4">{#each mine as l (l.id)}<li><ListingCard listing={l}/></li>{/each}</ul>
    {:else if !mineError}<div class="grid justify-items-center gap-2 rounded-xl border border-dashed py-10 text-center"><Tag class="size-8 text-muted-foreground"/><p class="font-medium">Nothing listed yet</p><p class="label">{host.canSell?'List one of your products, or write a listing with photos and a description.':'Your role does not allow listing.'}</p>{#if host.canSell}<Button size="sm" href="/shop/new"><Plus data-icon="inline-start"/>List a product</Button>{/if}</div>{/if}
   </section>
   <Orders {host} side="selling"/>
  {/if}</Tabs.Content>
  <Tabs.Content value="buying">{#if tab==='buying'}<Orders {host} side="buying"/>{/if}</Tabs.Content>
 </Tabs.Root>
{/if}
