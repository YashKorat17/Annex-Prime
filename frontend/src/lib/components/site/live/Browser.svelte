<script lang="ts">
 import type { Snippet } from 'svelte';
 import { Lock } from '@lucide/svelte';
 // A browser window around a live screen: its address bar shows the page's address on one.anxme.in.
 let { path = '', children, dark = false }: { path?: string; children: Snippet; dark?: boolean } = $props();
</script>

<div class={['flex size-full flex-col overflow-hidden rounded-[14px] border shadow-[0_40px_80px_-30px_rgba(0,0,0,.45)]', dark ? 'border-white/15 bg-neutral-900' : 'border-black/10 bg-white']}>
 <div class={['flex h-10 shrink-0 items-center gap-3 border-b px-4', dark ? 'border-white/10 bg-neutral-900' : 'border-black/[.07] bg-neutral-50']}>
  <span class="flex gap-1.5"><span class="size-3 rounded-full bg-[#ff5f57]"></span><span class="size-3 rounded-full bg-[#febc2e]"></span><span class="size-3 rounded-full bg-[#28c840]"></span></span>
  <span class={['mx-auto flex h-6 w-[420px] items-center justify-center gap-1.5 rounded-md text-[12px]', dark ? 'bg-white/10 text-white/70' : 'bg-white text-neutral-500 ring-1 ring-black/[.06]']}><Lock class="size-3"/>one.anxme.in/{path}</span>
  <span class="w-[52px]"></span>
 </div>
 <div class="relative min-h-0 flex-1">{@render children()}</div>
</div>
