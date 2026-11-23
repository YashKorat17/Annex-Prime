<script lang="ts">
 import type { Snippet } from 'svelte';
 import { Coins, FileText, Gem, LayoutDashboard, LayoutGrid, Network, Plus, ReceiptText, Search, Settings, ShoppingBasket, Store, Users, Wallet, Workflow, ArrowDownLeft, Bell } from '@lucide/svelte';
 import { appVersion } from '$lib/api';
 // The workspace as it looks signed in: the sidebar (menu.ts), the header with the metal switch, search and the new button.
 let { active, title, action = 'New invoice', children }: { active: string; title: string; action?: string; children: Snippet } = $props();
 const sections: [string, [string, typeof Users][]][] = [
  ['', [['Overview', LayoutDashboard], ['More apps', LayoutGrid]]],
  ['Sales', [['Customers', Users], ['Invoices', ReceiptText], ['Retail invoices', Store], ['Estimates', FileText], ['Payments', Wallet]]],
  ['Inventory', [['Products', Gem], ['Processes', Workflow], ['Metal stock', Coins]]],
  ['Finance', [['Expenses', ArrowDownLeft]]],
  ['Annex Ecosystem', [['AES invoices', Network], ['AnnexOne Shop', ShoppingBasket]]],
  ['Workspace', [['Settings', Settings]]],
 ];
</script>

<div class="flex size-full bg-white text-[13px] text-neutral-900">
 <aside class="flex w-[212px] shrink-0 flex-col border-r border-black/[.08]">
  <div class="flex h-12 shrink-0 items-center gap-2 border-b border-black/[.08] px-4"><img src="/brand.svg" alt="" class="size-6"/><b class="text-[15px] tracking-tight">AnnexOne</b><span class="text-[11px] text-neutral-400">v{appVersion}</span></div>
  <div class="mx-3 mt-3 flex items-center gap-2 rounded-md border border-black/10 px-2 py-1.5"><span class="grid size-7 place-items-center rounded bg-black text-[11px] font-semibold text-white">MG</span><span class="min-w-0"><span class="block truncate font-medium">Mehta Gold &amp; Silver</span><span class="block truncate text-[11px] text-neutral-500">Jewellers · mehta</span></span></div>
  <nav class="flex-1 px-3 py-1">
   {#each sections as [head, items] (head)}
    {#if head}<div class="mt-3 mb-0.5 px-2 text-[10px] font-medium tracking-wide text-neutral-400 uppercase">{head}</div>{/if}
    {#each items as [label, Icon] (label)}<div class={['flex items-center gap-2 rounded-md px-2 py-[5px]', label === active ? 'bg-black text-white' : 'text-neutral-700']}><Icon class="size-[15px]"/>{label}</div>{/each}
   {/each}
  </nav>
 </aside>
 <div class="flex min-w-0 flex-1 flex-col">
  <header class="flex h-12 shrink-0 items-center gap-2 border-b border-black/[.08] px-5">
   <h3 class="text-[15px] font-semibold">{title}</h3>
   <div class="ml-auto flex rounded-lg border border-black/10 p-0.5 text-[12px] font-semibold"><span class="flex items-center gap-1.5 rounded-md bg-black px-2.5 py-1 text-white"><span class="size-2 rounded-full bg-[#e6c56c]"></span>Gold</span><span class="flex items-center gap-1.5 px-2.5 py-1 text-neutral-500"><span class="size-2 rounded-full bg-[#c7cbd1]"></span>Silver</span></div>
   <span class="flex h-8 items-center gap-1.5 rounded-md border border-black/10 px-3 text-neutral-600"><Search class="size-3.5"/>Search<kbd class="ml-2 text-[10px] text-neutral-400">Ctrl K</kbd></span>
   <span class="grid size-8 place-items-center rounded-md text-neutral-600"><Bell class="size-4"/></span>
   {#if action}<span class="flex h-8 items-center gap-1.5 rounded-md bg-black px-3 font-medium text-white"><Plus class="size-3.5"/>{action}</span>{/if}
   <span class="grid size-8 place-items-center rounded-full bg-neutral-200 text-[11px] font-semibold">RM</span>
  </header>
  <div class="relative min-h-0 flex-1 overflow-hidden">{@render children()}</div>
 </div>
</div>
